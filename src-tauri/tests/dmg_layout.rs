//! The DMG window is two independent artefacts laid over each other: Finder places the icons
//! from `tauri.conf.json`, and the artwork under them is a PNG. Nothing at build time checks
//! that they agree, so these tests do.
//!
//! Finder facts, measured on a mounted window (macOS 27): an icon position is the CENTRE of
//! the 128 pt icon in content coordinates; `windowSize` is the outer frame, title bar
//! included; the background is drawn at its size in POINTS, i.e. pixels scaled by its DPI.
use std::path::{Path, PathBuf};

use serde_json::Value;

const TITLE_BAR: f64 = 32.0;
const ICON_HALF: f64 = 64.0;
/// Icon centre to the bottom of its 16 pt label.
const LABEL_BOTTOM: f64 = 98.0;

struct Layout {
    background: PathBuf,
    window: (f64, f64),
    app: (f64, f64),
    applications: (f64, f64),
}

struct Png {
    points: (f64, f64),
    scale: f64,
    bytes: Vec<u8>,
}

fn layout() -> Layout {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("tauri.conf.json")).unwrap();
    let conf: Value = serde_json::from_str(&text).unwrap();
    let dmg = &conf["bundle"]["macOS"]["dmg"];
    let pair = |key: &str, a: &str, b: &str| {
        (dmg[key][a].as_f64().unwrap(), dmg[key][b].as_f64().unwrap())
    };
    Layout {
        background: root.join(dmg["background"].as_str().unwrap()),
        window: pair("windowSize", "width", "height"),
        app: pair("appPosition", "x", "y"),
        applications: pair("applicationFolderPosition", "x", "y"),
    }
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Reads the size Finder will use: IHDR pixels divided by the pHYs density (72 dpi if absent).
fn png(path: &Path) -> Png {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    let pixels = (f64::from(be32(&bytes, 16)), f64::from(be32(&bytes, 20)));
    let mut scale = 1.0;
    let mut at = 8;
    while at + 12 <= bytes.len() {
        let len = be32(&bytes, at) as usize;
        if &bytes[at + 4..at + 8] == b"pHYs" {
            let per_metre = f64::from(be32(&bytes, at + 8));
            scale = (per_metre * 0.0254 / 72.0 * 100.0).round() / 100.0;
        }
        at += 12 + len;
    }
    Png {
        points: (pixels.0 / scale, pixels.1 / scale),
        scale,
        bytes,
    }
}

#[test]
fn background_is_retina_and_exactly_as_wide_as_the_window() {
    let (layout, png) = (layout(), png(&layout().background));
    assert_eq!(png.scale, 2.0, "background must be tagged 144 dpi");
    assert_eq!(png.points, layout.window);
}

#[test]
fn icons_share_a_baseline_and_mirror_each_other() {
    let l = layout();
    assert_eq!(l.app.1, l.applications.1, "icons sit at different heights");
    assert_eq!(
        l.app.0 + l.applications.0,
        l.window.0,
        "icons are not centred in the window"
    );
}

#[test]
fn icons_and_labels_fit_in_the_visible_content() {
    let l = layout();
    let visible = l.window.1 - TITLE_BAR;
    for (x, y) in [l.app, l.applications] {
        assert!(x - ICON_HALF >= 0.0 && x + ICON_HALF <= l.window.0);
        assert!(y - ICON_HALF >= 0.0 && y + LABEL_BOTTOM <= visible);
    }
}

/// `scripts/make-dmg.sh background` stamps the geometry it drew for into the PNG. Moving an
/// icon in `tauri.conf.json` without re-running it fails here instead of in the shipped window.
#[test]
fn background_was_drawn_for_the_configured_positions() {
    let (l, png) = (layout(), png(&layout().background));
    let stamp = format!(
        "window={}x{} app={},{} applications={},{}",
        l.window.0, l.window.1, l.app.0, l.app.1, l.applications.0, l.applications.1
    );
    assert!(
        png.bytes
            .windows(stamp.len())
            .any(|w| w == stamp.as_bytes()),
        "background.png was not generated for `{stamp}`; run scripts/make-dmg.sh background"
    );
}

/// Tauri's own DMG step asks Finder to save the window and does not notice when it saves only
/// half of it (white window, small icons). `pnpm dmg` writes the layout itself, so nothing may
/// lead back to the other path.
#[test]
fn the_installer_is_packed_by_our_own_script() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |path: PathBuf| -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let conf = read(root.join("tauri.conf.json"));
    assert_eq!(conf["bundle"]["targets"], serde_json::json!(["app"]));
    let package = read(root.join("../package.json"));
    let command = package["scripts"]["dmg"].as_str().unwrap_or_default();
    assert!(
        command.contains("scripts/build-release.sh"),
        "got `{command}`"
    );
}

/// The DMG goes to other people. What it holds has to be sealed, or their Mac calls it damaged,
/// and free of the paths of the Mac that built it; both have to happen before it is packed.
#[test]
fn the_app_is_sealed_and_free_of_local_paths_before_it_is_packed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = std::fs::read_to_string(root.join("../scripts/build-release.sh")).unwrap();
    let steps = [
        "--remap-path-prefix=$HOME=",
        "pnpm tauri build",
        "codesign --force --sign - --pagesize 4096",
        "codesign --verify --deep --strict",
        "grep -rqaF \"$HOME\"",
        "scripts/make-dmg.sh",
    ];
    let places: Vec<_> = steps.iter().map(|step| script.find(step)).collect();
    assert!(places.iter().all(Option::is_some), "{places:?}");
    assert!(places.is_sorted(), "{places:?}");
}
