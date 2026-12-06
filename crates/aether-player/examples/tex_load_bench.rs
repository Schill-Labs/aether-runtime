//! Loads a cooked pak and reports texture load time and VRAM: compressed upload versus the old
//! RGBA8-plus-mips expansion. Usage: `tex_load_bench <cooked.apak>`.
use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("usage: tex_load_bench <cooked.apak>");
    let t = Instant::now();
    let pak = aether_player::pak_loader::load_pak_from_path(std::path::Path::new(&path), None).expect("load pak");
    let load_ms = t.elapsed().as_secs_f64() * 1000.0;
    let (mut compressed, mut rgba_old, mut n) = (0usize, 0usize, 0usize);
    let t = Instant::now();
    for tex in &pak.textures {
        n += 1;
        match &tex.compressed {
            Some(c) => {
                compressed += c.vram_bytes();
                let _ = c.decode_rgba(); // what the old loader did for every texture
            }
            None => compressed += tex.rgba.len(),
        }
        // RGBA8 level 0 plus a full mip chain (the GPU generated mips), about 4/3 of level 0
        rgba_old += (tex.width as usize * tex.height as usize * 4) * 4 / 3;
    }
    let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
    println!("textures: {n}");
    println!("load (no expansion): {load_ms:.1} ms");
    println!("old loader extra decode of every texture: {decode_ms:.1} ms");
    println!("VRAM compressed all mips: {:.1} MiB", compressed as f64 / 1048576.0);
    println!("VRAM RGBA8 + mips (before): {:.1} MiB", rgba_old as f64 / 1048576.0);
    println!("ratio: {:.2}x smaller", rgba_old as f64 / compressed.max(1) as f64);
}
