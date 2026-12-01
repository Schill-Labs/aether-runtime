//! wgpu stub — no GPU dep until host rustc ≥1.87 (wgpu 30 MSRV).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackend {
    Stub,
    // Wgpu, // unlock with `wgpu` crate when MSRV allows
}

#[derive(Debug, Clone)]
pub struct RenderStub {
    pub backend: RenderBackend,
    pub width: u32,
    pub height: u32,
}

impl RenderStub {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            backend: RenderBackend::Stub,
            width,
            height,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
    }

    /// No-op frame; returns false to signal no GPU path yet.
    pub fn frame(&mut self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_frame() {
        let mut r = RenderStub::new(1280, 720);
        assert!(!r.frame());
        assert_eq!(r.backend, RenderBackend::Stub);
    }
}
