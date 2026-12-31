//! The three monochrome template icons, embedded at compile time.
//!
//! A template icon carries its shape in the alpha channel and lets macOS pick the colour, so it
//! inverts by itself with a dark menu bar. That is the whole reason these are flat silhouettes.
use tauri::image::Image;

use crate::core::errors::{AppError, AppResult};
use crate::core::text::msg;
use crate::tray::model::TrayHealth;

// The @2x assets: `tray-icon` scales whatever it is handed to 18 pt high
// (`icon_width = width / (height / 18.0)`), so the 36 px file is what stays crisp on a Retina
// menu bar. The 18 px siblings are committed for a non-Retina display and are not loaded here.
const RUNNING: &[u8] = include_bytes!("../../icons/tray/running@2x.png");
const PARTIAL: &[u8] = include_bytes!("../../icons/tray/partial@2x.png");
const STOPPED: &[u8] = include_bytes!("../../icons/tray/stopped@2x.png");

/// The icon for a health state. Decoding cannot realistically fail — the bytes are compiled in —
/// but the result is propagated rather than unwrapped (CLAUDE.md §4.3), and the caller draws the
/// menu without touching the icon when it does.
pub fn image_for(health: TrayHealth) -> AppResult<Image<'static>> {
    let bytes = match health {
        TrayHealth::AllRunning => RUNNING,
        TrayHealth::Partial => PARTIAL,
        TrayHealth::Stopped => STOPPED,
    };
    Image::from_bytes(bytes).map(Image::to_owned).map_err(|e| {
        AppError::internal(msg!(
            "Menü çubuğu simgesi okunamadı",
            "The menu bar icon could not be read"
        ))
        .details(e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_has_a_decodable_retina_template_icon() {
        for health in [
            TrayHealth::AllRunning,
            TrayHealth::Partial,
            TrayHealth::Stopped,
        ] {
            let image = image_for(health).unwrap_or_else(|e| panic!("{health:?}: {e}"));
            assert_eq!(image.width(), 36, "{health:?} is the @2x asset");
            assert_eq!(image.height(), 36);
            // A template icon carries its shape in the alpha channel only.
            let alpha: Vec<u8> = image.rgba().iter().skip(3).step_by(4).copied().collect();
            assert_eq!(alpha.len(), 36 * 36);
            let opaque = alpha.iter().filter(|a| **a > 128).count();
            assert!(opaque > 100, "{health:?} is nearly empty: {opaque}");
            assert!(opaque < 36 * 36, "{health:?} has no transparent margin");
        }
    }

    #[test]
    fn the_three_states_really_look_different() {
        let count = |health| {
            image_for(health)
                .expect("every state has an icon")
                .rgba()
                .iter()
                .skip(3)
                .step_by(4)
                .filter(|a| **a > 128)
                .count()
        };
        let running = count(TrayHealth::AllRunning);
        let partial = count(TrayHealth::Partial);
        let stopped = count(TrayHealth::Stopped);
        assert!(
            running > partial && partial > stopped,
            "{running} {partial} {stopped}"
        );
    }
}
