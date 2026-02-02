mod image;
mod server;

use image::{create_shared_state, generate_filename, generate_placeholder};
use server::create_router;
use std::env;
use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    // Parse CLI arguments for port/address
    let args: Vec<String> = env::args().collect();
    let addr = parse_address(&args);

    // Create shared state
    let state = create_shared_state();

    // Generate and set placeholder image
    match generate_placeholder() {
        Ok(png_data) => {
            let filename = generate_filename(&png_data);
            println!("Generated placeholder image: {} ({} bytes)", filename, png_data.len());
            let mut state_write = state.write();
            state_write.png_data = png_data;
            state_write.filename = filename;
        }
        Err(e) => {
            eprintln!("Warning: Failed to generate placeholder: {}", e);
        }
    }

    // Create router
    let app = create_router(state);

    // Start server
    println!("TRMNL BYOS server starting on {}", addr);
    println!("Endpoints:");
    println!("  GET  /api/display  - Device polling endpoint");
    println!("  GET  /image        - Serve current image");
    println!("  POST /image        - Set image (PNG upload or ?url=)");
    println!("  POST /svg          - Set image from SVG");

    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("Failed to bind address");

    axum::serve(listener, app)
        .await
        .expect("Server error");
}

fn parse_address(args: &[String]) -> SocketAddr {
    let arg = args.get(1).map(|s| s.as_str()).unwrap_or("8080");

    // Try parsing as full address (host:port)
    if let Ok(addr) = arg.parse::<SocketAddr>() {
        return addr;
    }

    // Try parsing as port only
    if let Ok(port) = arg.parse::<u16>() {
        return SocketAddr::from(([0, 0, 0, 0], port));
    }

    // Default
    eprintln!("Invalid address '{}', using default 0.0.0.0:8080", arg);
    SocketAddr::from(([0, 0, 0, 0], 8080))
}
