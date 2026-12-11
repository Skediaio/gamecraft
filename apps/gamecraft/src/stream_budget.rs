//! The memory budget the page streams within (`docs/design/streaming.md`, *The browser*): a
//! page has far less memory than a native host, so the window in a browser starts a streamer
//! with a budget where the native window streams only when `view.streaming` asks for it. The
//! rule is pure: the browser's word of the device and the page's `?memory=` are its inputs, and
//! what it decides is told in sentences for the console.

use gamecraft_project::streaming::{DEFAULT_MEMORY_BYTES, MAX_MEMORY_BYTES, MIN_MEMORY_BYTES};

/// The share of the device's memory the page takes for what it streams: an eighth. The browser
/// says roughly how much the device has (`navigator.deviceMemory`), rounded down to a power of
/// two and no more than 8 GiB; the rest is for the page itself, its tab and the other tabs.
pub const DEVICE_MEMORY_SHARE: f64 = 8.0;

const BYTES_PER_MIB: f64 = 1_048_576.0;
const BYTES_PER_GIB: f64 = 1_073_741_824.0;

/// Where the page's budget came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// `?memory=<MiB>`.
    Asked,
    /// An eighth of what the browser says the device has.
    Device { gib: f64 },
    /// The browser said nothing usable: the default.
    Default,
}

/// The page's memory budget: `bytes` is `None` when the page streams not at all (`?memory=0`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageBudget {
    /// The budget in bytes; `None`: the whole world stays resident, as without streaming.
    pub bytes: Option<u64>,
    /// Where it came from; `None` with no budget.
    pub source: Option<Source>,
}

/// The budget the page streams within. `asked` is `?memory=`'s value: a whole number of MiB
/// from 1 to 1048576 is the budget and `0` streams not at all; anything else is told in a
/// sentence and the browser's word of the device decides. `device_memory_gib` is what the
/// browser said of the device (`None`: it does not, or nothing usable): an eighth of it
/// ([`DEVICE_MEMORY_SHARE`]) is the budget, and [`DEFAULT_MEMORY_BYTES`] when there is
/// nothing. The result is within what the settings take. The sentences are for the console:
/// what was decided and why, or why `?memory=` was not used.
pub fn page_budget(
    asked: Option<&str>,
    device_memory_gib: Option<f64>,
) -> (PageBudget, Vec<String>) {
    let mut told = Vec::new();
    if let Some(text) = asked {
        match text.trim().parse::<u64>() {
            Ok(0) => {
                return (
                    PageBudget {
                        bytes: None,
                        source: None,
                    },
                    vec![
                        "?memory=0: the page keeps the whole world resident and streams no \
                         cells"
                            .into(),
                    ],
                );
            }
            Ok(mib) if mib >= 1 && mib as f64 * BYTES_PER_MIB <= MAX_MEMORY_BYTES as f64 => {
                let bytes = mib.saturating_mul(BYTES_PER_MIB as u64);
                return (
                    PageBudget {
                        bytes: Some(bytes),
                        source: Some(Source::Asked),
                    },
                    vec![format!(
                        "The page streams its cells within {mib} MiB (?memory={mib}); what they \
                         hold is counted, never timed"
                    )],
                );
            }
            _ => told.push(format!(
                "?memory={text} is not a whole number of MiB from 1 to {}, nor 0 for none: the \
                 browser's word of the device is used instead",
                MAX_MEMORY_BYTES / BYTES_PER_MIB as u64
            )),
        }
    }
    let gib = device_memory_gib.filter(|gib| gib.is_finite() && *gib > 0.0);
    let (bytes, source, why) = match gib {
        Some(gib) => {
            let bytes = (gib / DEVICE_MEMORY_SHARE * BYTES_PER_GIB).round();
            let bytes = if bytes >= MAX_MEMORY_BYTES as f64 {
                MAX_MEMORY_BYTES
            } else {
                (bytes.max(MIN_MEMORY_BYTES as f64)) as u64
            };
            (
                bytes,
                Source::Device { gib },
                format!(
                    "The page streams its cells within {} MiB, an eighth of the device's {gib} \
                     GiB (navigator.deviceMemory, approximate)",
                    bytes / BYTES_PER_MIB as u64
                ),
            )
        }
        None => (
            DEFAULT_MEMORY_BYTES,
            Source::Default,
            format!(
                "The browser does not say how much memory the device has \
                 (navigator.deviceMemory): the page streams within {} MiB",
                DEFAULT_MEMORY_BYTES / BYTES_PER_MIB as u64
            ),
        ),
    };
    told.push(why);
    (
        PageBudget {
            bytes: Some(bytes),
            source: Some(source),
        },
        told,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1_048_576;

    #[test]
    fn a_whole_number_of_mib_is_the_budget_and_zero_streams_not_at_all() {
        let (budget, told) = page_budget(Some("512"), Some(8.0));
        assert_eq!(
            budget,
            PageBudget {
                bytes: Some(512 * MIB),
                source: Some(Source::Asked)
            }
        );
        assert_eq!(told.len(), 1);
        assert!(told[0].contains("?memory=512") && told[0].contains("512 MiB"));
        let (budget, _) = page_budget(Some(" 64 "), None);
        assert_eq!(budget.bytes, Some(64 * MIB));
        let (budget, _) = page_budget(Some("1048576"), None);
        assert_eq!(budget.bytes, Some(MAX_MEMORY_BYTES));
        let (budget, told) = page_budget(Some("0"), Some(8.0));
        assert_eq!(budget.bytes, None);
        assert_eq!(budget.source, None);
        assert!(told[0].contains("?memory=0"));
    }

    #[test]
    fn a_value_that_is_no_number_of_mib_is_told_and_the_device_decides() {
        for text in ["", "abc", "-5", "0.5", "1.5", "1048577", "1e3", "NaN"] {
            let (budget, told) = page_budget(Some(text), Some(4.0));
            assert_eq!(budget.source, Some(Source::Device { gib: 4.0 }), "{text}");
            assert_eq!(budget.bytes, Some(512 * MIB), "{text}");
            assert_eq!(told.len(), 2, "{text}: {told:?}");
            assert!(
                told[0].contains(&format!("?memory={text}"))
                    && told[0].contains("1 to 1048576")
                    && told[0].contains("0 for none"),
                "{text}: {}",
                told[0]
            );
            assert!(
                told[1].contains("512 MiB") && told[1].contains("4 GiB"),
                "{text}"
            );
        }
    }

    #[test]
    fn an_eighth_of_the_device_s_memory_is_the_budget_and_the_default_without_it() {
        // What Chromium says: a power of two, 0.25 at the least and 8 at the most.
        for (gib, mib) in [
            (0.25, 32),
            (0.5, 64),
            (1.0, 128),
            (2.0, 256),
            (4.0, 512),
            (8.0, 1024),
        ] {
            let (budget, told) = page_budget(None, Some(gib));
            assert_eq!(budget.bytes, Some(mib * MIB), "{gib} GiB");
            assert_eq!(budget.source, Some(Source::Device { gib }));
            assert_eq!(told.len(), 1);
            assert!(
                told[0].contains(&format!("{mib} MiB"))
                    && told[0].contains("navigator.deviceMemory"),
                "{}",
                told[0]
            );
        }
        // Nothing usable: the default.
        for gib in [
            None,
            Some(0.0),
            Some(-1.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
        ] {
            let (budget, told) = page_budget(None, gib);
            assert_eq!(budget.bytes, Some(DEFAULT_MEMORY_BYTES), "{gib:?}");
            assert_eq!(budget.source, Some(Source::Default), "{gib:?}");
            assert!(told[0].contains("navigator.deviceMemory"), "{gib:?}");
        }
        assert_eq!(
            page_budget(None, None).0.bytes,
            Some(DEFAULT_MEMORY_BYTES),
            "the default is the engine's"
        );
        // Within what the settings take, whatever the browser says.
        assert!(page_budget(None, Some(f64::MAX)).0.bytes == Some(MAX_MEMORY_BYTES));
        assert!(page_budget(None, Some(1e-9)).0.bytes == Some(MIN_MEMORY_BYTES));
    }
}
