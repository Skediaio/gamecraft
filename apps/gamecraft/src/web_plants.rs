//! The browser's storage of the kept plants ([`crate::plant_shelf`]): IndexedDB, a record per
//! page and generator, each one uncompressed blob.

use crate::plant_shelf::{KeptPlants, Piece, Store};
use crate::web::{console, describe};
use gamecraft_world::World;
use js_sys::{Array, Promise, Uint8Array};
use std::ops::Range;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Blob, IdbDatabase, IdbRequest, IdbTransaction, IdbTransactionMode};

/// The database, and its one object store.
const DATABASE: &str = "gamecraft.plants";
const RECORDS: &str = "records";
/// How long the storage may take to open or to answer: after it the plants are generated.
const PATIENCE_MS: i32 = 5_000;

impl Piece for Uint8Array {
    fn holding(bytes: &[u8]) -> Self {
        Uint8Array::from(bytes)
    }

    fn size(&self) -> usize {
        self.length() as usize
    }

    fn part(&self, range: Range<usize>) -> Option<Self> {
        if range.start > range.end || range.end > self.size() {
            return None;
        }
        let (start, end) = (
            u32::try_from(range.start).ok()?,
            u32::try_from(range.end).ok()?,
        );
        Some(self.subarray(start, end))
    }

    fn copied(&self) -> Vec<u8> {
        self.to_vec()
    }
}

/// The page's database.
pub struct Browser(IdbDatabase);

impl Drop for Browser {
    fn drop(&mut self) {
        self.0.close();
    }
}

/// What `promise` gives, or an error when it takes longer than [`PATIENCE_MS`].
async fn in_time(promise: Promise) -> Result<JsValue, String> {
    let window = web_sys::window().ok_or("the page has no window")?;
    let silent = Promise::new(&mut |_, reject| {
        let why = JsValue::from_str("the browser's storage did not answer");
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_1(
            &reject,
            PATIENCE_MS,
            &why,
        );
    });
    JsFuture::from(Promise::race(&Array::of2(&promise, &silent)))
        .await
        .map_err(|e| describe(&e))
}

/// The result of `request`, once it has one.
async fn answer(request: &IdbRequest) -> Result<JsValue, String> {
    in_time(Promise::new(&mut |done, failed| {
        request.set_onsuccess(Some(&done));
        request.set_onerror(Some(&failed));
    }))
    .await
    .map_err(|why| match request.error() {
        Ok(Some(e)) => describe(&e),
        _ => why,
    })?;
    request.result().map_err(|e| describe(&e))
}

/// Waits until `change` is kept, whole; it takes the time it takes.
async fn kept(change: &IdbTransaction) -> Result<(), String> {
    JsFuture::from(Promise::new(&mut |done, failed| {
        change.set_oncomplete(Some(&done));
        change.set_onabort(Some(&failed));
    }))
    .await
    .map(|_| ())
    .map_err(|_| match change.error() {
        Some(e) => describe(&e),
        None => "the browser gave the change up".to_string(),
    })
}

impl Browser {
    async fn open() -> Result<Browser, String> {
        let request = web_sys::window()
            .ok_or("the page has no window")?
            .indexed_db()
            .map_err(|e| describe(&e))?
            .ok_or("this page has no storage")?
            .open_with_u32(DATABASE, 1)
            .map_err(|e| describe(&e))?;
        let new = request.clone();
        // Called when the database is made, also when that is after our patience.
        let make = Closure::once_into_js(move || {
            if let Ok(database) = new.result()
                && let Ok(database) = database.dyn_into::<IdbDatabase>()
            {
                let _ = database.create_object_store(RECORDS);
            }
        });
        request.set_onupgradeneeded(Some(make.unchecked_ref()));
        let database = answer(&request).await?;
        database
            .dyn_into()
            .map(Browser)
            .map_err(|_| "the browser's storage gave no database".to_string())
    }

    fn change(&self, mode: IdbTransactionMode) -> Result<IdbTransaction, String> {
        self.0
            .transaction_with_str_and_mode(RECORDS, mode)
            .map_err(|e| describe(&e))
    }
}

impl Store for Browser {
    type Piece = Uint8Array;

    async fn names(&self) -> Result<Vec<String>, String> {
        let change = self.change(IdbTransactionMode::Readonly)?;
        let request = change
            .object_store(RECORDS)
            .and_then(|records| records.get_all_keys())
            .map_err(|e| describe(&e))?;
        let names = answer(&request).await?;
        Ok(Array::from(&names)
            .iter()
            .filter_map(|name| name.as_string())
            .collect())
    }

    async fn read(&self, name: &str) -> Result<Option<Uint8Array>, String> {
        let change = self.change(IdbTransactionMode::Readonly)?;
        let request = change
            .object_store(RECORDS)
            .and_then(|records| records.get(&JsValue::from_str(name)))
            .map_err(|e| describe(&e))?;
        let Ok(blob) = answer(&request).await?.dyn_into::<Blob>() else {
            return Ok(None);
        };
        let bytes = in_time(blob.array_buffer()).await?;
        Ok(Some(Uint8Array::new(&bytes)))
    }

    async fn write(&self, name: &str, pieces: Vec<Uint8Array>) -> Result<(), String> {
        let parts: Array = pieces.iter().collect();
        let blob = Blob::new_with_u8_array_sequence(&parts).map_err(|e| describe(&e))?;
        let change = self.change(IdbTransactionMode::Readwrite)?;
        change
            .object_store(RECORDS)
            .and_then(|records| records.put_with_key(&blob, &JsValue::from_str(name)))
            .map_err(|e| describe(&e))?;
        kept(&change).await
    }

    async fn remove(&self, name: &str) -> Result<(), String> {
        let change = self.change(IdbTransactionMode::Readwrite)?;
        change
            .object_store(RECORDS)
            .and_then(|records| records.delete(&JsValue::from_str(name)))
            .map_err(|e| describe(&e))?;
        kept(&change).await
    }
}

/// The kept plants of the page's `world`; `None` when it has no plant, or the browser no
/// storage (a private window that refuses it): they are generated, as before.
pub async fn open(world: &World) -> Option<KeptPlants<Browser>> {
    world.entities().find(|e| e.plant().is_some())?;
    let page = web_sys::window()?.location().pathname().ok()?;
    let page = format!("{page}|{}", world.name);
    match Browser::open().await {
        Ok(browser) => Some(KeptPlants::open(browser, &page).await),
        Err(why) => {
            console(&format!(
                "GameCraft: this browser keeps no plants from one visit to the next ({why}); \
                 they are generated"
            ));
            None
        }
    }
}

/// The world is built: writes what is to be kept, beside the frames.
pub fn settle(plants: KeptPlants<Browser>) {
    wasm_bindgen_futures::spawn_local(async move {
        if let Some(line) = plants.settle().await {
            console(&line);
        }
    });
}
