#[path = "src/icon.rs"]
mod icon;

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR not set");
        let ico_path = std::path::Path::new(&out_dir).join("app.ico");
        write_ico(&ico_path, 32).expect("failed to write app.ico");

        let mut res = winresource::WindowsResource::new();
        res.set_manifest_file("app.manifest");
        res.set_icon(ico_path.to_str().expect("invalid ico path"));
        if let Err(err) = res.compile() {
            eprintln!("cargo:warning=failed to embed Windows resources: {err}");
        }
    }
}

fn write_ico(path: &std::path::Path, size: u32) -> std::io::Result<()> {
    use std::io::Write;
    let rgba = icon::render_logo_rgba(size);
    let pixel_bytes = (size * size * 4) as u32;
    let mask_row_bytes = ((size + 31) / 32) * 4;
    let mask_bytes = mask_row_bytes * size;
    let image_size = 40 + pixel_bytes + mask_bytes;

    let mut data = Vec::with_capacity((22 + image_size) as usize);
    // ICONDIR
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    data.push(size as u8);
    data.push(size as u8);
    data.push(0);
    data.push(0);
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&image_size.to_le_bytes());
    data.extend_from_slice(&22u32.to_le_bytes());

    // BITMAPINFOHEADER (height is 2*size for XOR + AND mask)
    data.extend_from_slice(&40u32.to_le_bytes());
    data.extend_from_slice(&(size as i32).to_le_bytes());
    data.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&32u16.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&(pixel_bytes + mask_bytes).to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());

    // Bottom-up BGRA pixels
    for y in (0..size).rev() {
        for x in 0..size {
            let idx = ((y * size + x) * 4) as usize;
            data.push(rgba[idx + 2]);
            data.push(rgba[idx + 1]);
            data.push(rgba[idx]);
            data.push(rgba[idx + 3]);
        }
    }

    // AND mask (all 0s since 32-bit alpha channel is used)
    data.resize(data.len() + mask_bytes as usize, 0);

    let mut file = std::fs::File::create(path)?;
    file.write_all(&data)
}
