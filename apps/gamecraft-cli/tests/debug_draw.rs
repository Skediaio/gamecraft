//! Pixel checks of debug annotations through the protocol's still renderer.

mod common;

use common::{Server, Temp};
use serde_json::json;
use std::path::Path;

#[test]
fn debug_draw_picture() {
    let dir = Temp::new("debug-draw");
    let mut server = Server::start(
        "serve",
        &["--automation-write-root", dir.0.to_str().unwrap()],
        &dir.0,
    );
    server.ok("file.new", json!({"name":"Annotations"}));
    server.ok("terrain.set", json!({"kind":"flat","size_m":64,"cell_m":2}));
    server.ok("entity.add", json!({
        "name":"Cube","position":[-3,0,0],
        "components":[{"type":"shape","kind":"box","size":[2,2,2],"color":[0.45,0.45,0.45],"solid":true}]
    }));
    server.ok(
        "entity.add",
        json!({"name":"Scout","at":[0,0],"components":[{"type":"character"}]}),
    );
    let picture = json!({
        "width":1280,"height":720,"path":"debug-draw.png",
        "camera":{"position":[0,5,12],"target":[0,1.2,0],"fov_y_deg":45}
    });
    let baseline = server.reply("view.render", picture.clone());
    if baseline["error"]
        .as_str()
        .is_some_and(|error| error.contains("no GPU was found"))
    {
        assert_ne!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref(),
            Ok("1"),
            "{baseline}"
        );
        eprintln!("skipped: no GPU adapter on this machine");
        return;
    }
    assert_eq!(baseline["ok"], true, "{baseline}");
    server.ok("debug.draw", json!({"shapes":[
        {"kind":"box","center":[-3,1,0],"half_sizes":[1.05,1.05,1.05],"color":"#ff0000"},
        {"kind":"text","position":[0,2.4,0],"text":"Scout","color":"#ffff00"},
        {"kind":"text","position":[-3,0.9,-1.2],"text":"Hidden","color":"#FF00FF"},
        {"kind":"line","from":[-3.5,0.9,-1.2],"to":[-2.5,0.9,-1.2],"color":"#ff00ff"},
        {"kind":"line","from":[-3.5,0.6,-1.2],"to":[-2.5,0.6,-1.2],"color":"#ff8800","depth_test":false}
    ]}));
    assert_eq!(
        server.ok(
            "nav.path",
            json!({"from":[-2.5,3],"to":[2.5,3],"debug":true})
        )["ok"],
        true
    );
    assert_eq!(
        server.ok(
            "query.raycast",
            json!({"origin":[3,3,0],"direction":[0,-1,0],"debug":true})
        )["hit"],
        true
    );
    server.ok("view.render", picture);
    assert!(server.finish());

    let source = dir.path("debug-draw.png");
    let evidence = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/debug-evidence");
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::copy(&source, evidence.join("debug-draw.png")).unwrap();

    let mut reader = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(source).unwrap(),
    ))
    .read_info()
    .unwrap();
    let mut bytes = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut bytes).unwrap();
    assert_eq!((info.width, info.height), (1280, 720));
    let samples = info.color_type.samples();
    let pixels = bytes[..info.buffer_size()].chunks_exact(samples);
    let count = |[x0, y0, x1, y1]: [usize; 4], matches: fn(u8, u8, u8) -> bool| {
        pixels
            .clone()
            .enumerate()
            .filter(|(index, rgb)| {
                let (x, y) = (index % 1280, index / 1280);
                (x0..x1).contains(&x) && (y0..y1).contains(&y) && matches(rgb[0], rgb[1], rgb[2])
            })
            .count()
    };
    assert!(
        count([280, 240, 535, 500], |r, g, b| r > 230 && g < 45 && b < 45) > 200,
        "red box"
    );
    assert!(
        count([350, 465, 930, 610], |r, g, b| r < 50 && g > 230 && b < 95) > 150,
        "green path"
    );
    assert!(
        count([600, 240, 680, 292], |r, g, b| r > 210 && g > 210 && b < 80) > 20,
        "yellow label"
    );
    let cyan = |r, g, b| r < 55 && g > 175 && b > 220;
    assert!(count([823, 230, 880, 423], cyan) > 100, "cyan ray");
    assert!(count([835, 430, 870, 456], cyan) > 25, "cyan hit marker");
    assert_eq!(
        count([280, 240, 535, 500], |r, g, b| r > 210 && g < 70 && b > 210),
        0,
        "occluded label and line"
    );
    assert!(
        count([280, 240, 535, 500], |r, g, b| r > 220
            && (110..155).contains(&g)
            && b < 50)
            > 20,
        "line drawn over the cube"
    );
}
