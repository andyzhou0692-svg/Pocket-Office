//! The original Vivian companion: pin, focus timer and read-only approval indicators.
mod approvals;
mod codex_bridge;
#[cfg(unix)]
mod codex_connect;
mod popup;
mod scene;
use anyhow::Result;
use image::RgbImage;
pub(super) use popup::{create, snapshot, Destination, Host};

pub(crate) fn configure_observer(on: bool) -> Result<()> {
    #[cfg(unix)]
    {
        codex_connect::configure(on, &std::env::current_exe()?)
    }
    #[cfg(not(unix))]
    {
        let _ = on;
        anyhow::bail!("The optional Codex approval observer is only supported on Unix")
    }
}
pub(crate) fn forward_event() {
    #[cfg(unix)]
    codex_bridge::forward();
}

fn copy_rgb(image: &RgbImage, dest: &mut [u32]) -> Result<()> {
    anyhow::ensure!(
        image.pixels().len() == dest.len(),
        "preview and native frame sizes differ"
    );
    for (pixel, dest) in image.pixels().zip(dest) {
        let [r, g, b] = pixel.0;
        *dest = u32::from_be_bytes([0, r, g, b]);
    }
    Ok(())
}
