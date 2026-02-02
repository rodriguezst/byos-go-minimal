use parking_lot::RwLock;
use std::sync::Arc;
use tiny_skia::Pixmap;

const TARGET_WIDTH: u32 = 800;
const TARGET_HEIGHT: u32 = 480;
const MAX_PNG_SIZE: usize = 90 * 1024; // 90KB

// Embed DejaVu Sans font directly in the binary for scratch container compatibility
const EMBEDDED_FONT: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");

#[derive(Clone, Default)]
pub struct ImageState {
    pub png_data: Vec<u8>,
    pub filename: String,
}

pub type SharedImageState = Arc<RwLock<ImageState>>;

pub fn create_shared_state() -> SharedImageState {
    Arc::new(RwLock::new(ImageState::default()))
}

/// Generate a placeholder image with "No image set" text
pub fn generate_placeholder() -> Result<Vec<u8>, String> {
    let svg_data = r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="800" height="480" viewBox="0 0 800 480">
  <rect width="800" height="480" fill="white"/>
  <text x="400" y="240" font-family="sans-serif" font-size="32" fill="#888888" text-anchor="middle" dominant-baseline="middle">No image set</text>
</svg>"##;

    render_svg(svg_data.as_bytes())
}

/// Render SVG data to PNG, centered on 800x480 white canvas
pub fn render_svg(svg_data: &[u8]) -> Result<Vec<u8>, String> {
    // Create font database with embedded font
    let mut fontdb = usvg::fontdb::Database::new();

    // Load embedded font first (guaranteed to be available)
    fontdb.load_font_data(EMBEDDED_FONT.to_vec());

    // Also try to load system fonts if available (for development/non-scratch containers)
    fontdb.load_system_fonts();

    // Set DejaVu Sans as the default sans-serif font
    fontdb.set_sans_serif_family("DejaVu Sans");

    let options = usvg::Options {
        fontdb: Arc::new(fontdb),
        ..Default::default()
    };

    let tree = usvg::Tree::from_data(svg_data, &options)
        .map_err(|e| format!("Failed to parse SVG: {}", e))?;

    // Get SVG dimensions
    let svg_size = tree.size();
    let svg_width = svg_size.width();
    let svg_height = svg_size.height();

    // Calculate scale to fit in TARGET_WIDTH x TARGET_HEIGHT
    let scale_x = TARGET_WIDTH as f32 / svg_width;
    let scale_y = TARGET_HEIGHT as f32 / svg_height;
    let scale = scale_x.min(scale_y);

    let scaled_w = svg_width * scale;
    let scaled_h = svg_height * scale;

    // Center offset
    let offset_x = (TARGET_WIDTH as f32 - scaled_w) / 2.0;
    let offset_y = (TARGET_HEIGHT as f32 - scaled_h) / 2.0;

    // Create white canvas
    let mut pixmap = Pixmap::new(TARGET_WIDTH, TARGET_HEIGHT)
        .ok_or("Failed to create pixmap")?;
    pixmap.fill(tiny_skia::Color::WHITE);

    // Render SVG with transform
    let transform = tiny_skia::Transform::from_scale(scale, scale)
        .post_translate(offset_x, offset_y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // Encode to PNG and try to fit within size limit
    encode_png_with_compression(&pixmap)
}

/// Encode pixmap to PNG with compression attempts if needed
fn encode_png_with_compression(pixmap: &Pixmap) -> Result<Vec<u8>, String> {
    // First attempt: standard RGBA encoding with maximum compression
    let png_data = encode_png_rgba(pixmap, png::Compression::Best)?;
    if png_data.len() <= MAX_PNG_SIZE {
        return Ok(png_data);
    }
    eprintln!("PNG size {} bytes exceeds limit, trying grayscale", png_data.len());

    // Second attempt: convert to grayscale
    let png_data = encode_png_grayscale(pixmap)?;
    if png_data.len() <= MAX_PNG_SIZE {
        return Ok(png_data);
    }
    eprintln!("Grayscale PNG size {} bytes still exceeds limit", png_data.len());

    // Third attempt: 1-bit black and white with dithering
    let png_data = encode_png_1bit(pixmap)?;
    if png_data.len() <= MAX_PNG_SIZE {
        return Ok(png_data);
    }

    Err(format!(
        "PNG size {} bytes exceeds maximum of {} bytes even after compression",
        png_data.len(),
        MAX_PNG_SIZE
    ))
}

fn encode_png_rgba(pixmap: &Pixmap, compression: png::Compression) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, pixmap.width(), pixmap.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(compression);

        let mut writer = encoder.write_header()
            .map_err(|e| format!("PNG header error: {}", e))?;
        writer.write_image_data(pixmap.data())
            .map_err(|e| format!("PNG write error: {}", e))?;
    }
    Ok(buf)
}

fn encode_png_grayscale(pixmap: &Pixmap) -> Result<Vec<u8>, String> {
    let width = pixmap.width();
    let height = pixmap.height();
    let data = pixmap.data();

    // Convert RGBA to grayscale
    let grayscale: Vec<u8> = data
        .chunks(4)
        .map(|pixel| {
            let r = pixel[0] as u32;
            let g = pixel[1] as u32;
            let b = pixel[2] as u32;
            // Standard luminance formula
            ((r * 299 + g * 587 + b * 114) / 1000) as u8
        })
        .collect();

    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Best);

        let mut writer = encoder.write_header()
            .map_err(|e| format!("PNG header error: {}", e))?;
        writer.write_image_data(&grayscale)
            .map_err(|e| format!("PNG write error: {}", e))?;
    }
    Ok(buf)
}

fn encode_png_1bit(pixmap: &Pixmap) -> Result<Vec<u8>, String> {
    let width = pixmap.width();
    let height = pixmap.height();
    let data = pixmap.data();

    // Convert RGBA to 1-bit black and white with simple threshold
    let row_bytes = (width as usize).div_ceil(8);
    let mut bitmap: Vec<u8> = vec![0; row_bytes * height as usize];

    for y in 0..height as usize {
        for x in 0..width as usize {
            let idx = (y * width as usize + x) * 4;
            let r = data[idx] as u32;
            let g = data[idx + 1] as u32;
            let b = data[idx + 2] as u32;
            let gray = (r * 299 + g * 587 + b * 114) / 1000;

            // White = 1, Black = 0 in PNG 1-bit
            if gray > 127 {
                let byte_idx = y * row_bytes + x / 8;
                let bit_idx = 7 - (x % 8);
                bitmap[byte_idx] |= 1 << bit_idx;
            }
        }
    }

    let mut buf = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut buf, width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::One);
        encoder.set_compression(png::Compression::Best);

        let mut writer = encoder.write_header()
            .map_err(|e| format!("PNG header error: {}", e))?;
        writer.write_image_data(&bitmap)
            .map_err(|e| format!("PNG write error: {}", e))?;
    }
    Ok(buf)
}

/// Validate and optionally re-encode PNG data
pub fn validate_png(data: &[u8]) -> Result<Vec<u8>, String> {
    // Just verify it's a valid PNG by trying to decode header
    let decoder = png::Decoder::new(data);
    let reader = decoder.read_info()
        .map_err(|e| format!("Invalid PNG: {}", e))?;
    let info = reader.info();

    eprintln!("PNG: {}x{}, {} bytes", info.width, info.height, data.len());

    if data.len() > MAX_PNG_SIZE {
        return Err(format!(
            "PNG size {} bytes exceeds maximum of {} bytes",
            data.len(),
            MAX_PNG_SIZE
        ));
    }

    Ok(data.to_vec())
}

/// Generate a filename from PNG data (hash-based)
pub fn generate_filename(data: &[u8]) -> String {
    // Simple hash using first/last bytes and length
    let len = data.len();
    let hash: u64 = data.iter().enumerate().fold(0u64, |acc, (i, &b)| {
        acc.wrapping_add((b as u64).wrapping_mul(i as u64 + 1))
    });
    format!("{:016x}-{}.png", hash, len)
}
