//! Writes `assets/icon.ico`, the icon for the .exe and the installer, from
//! the drawing in `src/icon.rs`. Run it after changing that drawing:
//!
//! ```text
//! cargo run --example make_icon
//! ```

use std::{fs, path::Path};

fn main() -> std::io::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon.ico");
    let file = solander::icon::ico_file();
    fs::write(&path, &file)?;
    println!(
        "Wrote {} ({} KB, {} sizes)",
        path.display(),
        file.len().div_ceil(1024),
        solander::icon::ICO_SIZES.len()
    );
    Ok(())
}
