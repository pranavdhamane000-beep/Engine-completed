//! Single adapter-acquisition point for every GPU test binary in
//! `anim_render`.
//!
//! Before this module each test file owned a copy of `fn gpu() -> Option<..>`
//! and the caller turned `None` into an early `return`. Measured consequence
//! (WP22 Tier 3, ADR-0023): with an unavailable backend set planted in place
//! of `Backends::all()`, all eight G5 goldens reported `8 passed; 0 failed`
//! in 0.01s while reading zero pixels. A GPU test that could not get a device
//! was indistinguishable from one that verified the hardware correctly, so
//! "G5 goldens 8/8" was a claim about the machine, not about the code.
//!
//! A missing adapter is now a FAILURE. `tests/gpu_adapter_gate.rs` holds the
//! negative control (an unavailable backend set must panic) and the positive
//! control (the real adapter still yields a device that submits work), so
//! this refusal cannot degrade into an unconditional panic or silently lose
//! its teeth.

use wgpu::Backends;

/// Acquire a device/queue pair over `backends`, or `None` when that set
/// yields no adapter or no device.
///
/// Kept public (and reached by [`require_gpu_with`]) so the gate test can
/// distinguish "no adapter" from "adapter but no device" instead of only
/// observing the panic.
pub fn try_gpu(label: &str, backends: Backends) -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance =
        wgpu::Instance::new(&wgpu::InstanceDescriptor { backends, ..Default::default() });
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok()?;
    if let Ok(expected) = std::env::var("ANIM_TEST_EXPECT_ADAPTER") {
        let info = adapter.get_info();
        assert!(
            info.name.contains(&expected),
            "{label}: expected {expected}, used {}",
            info.name
        );
        eprintln!("{label}: {} ({:?})", info.name, info.backend);
    }
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some(&format!("anim_render.{label}")),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        memory_hints: Default::default(),
        trace: Default::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
    }))
    .ok()
}

/// Device + queue over an explicit backend set. Panics if that set yields no
/// usable adapter, because a test that rendered nothing is not evidence.
///
/// Reached through [`require_gpu`] in every binary that includes this module,
/// so it is live in all of them and needs no dead-code suppression.
pub fn require_gpu_with(label: &str, backends: Backends) -> (wgpu::Device, wgpu::Queue) {
    try_gpu(label, backends).unwrap_or_else(|| {
        panic!(
            "{label}: no GPU adapter or device could be acquired, so this test \
             examined no pixels and CANNOT count as a pass. Run \
             `cargo run --bin wp00_gpu` to see what this machine exposes \
             (ADR-0023: a skipped GPU check is not a passing GPU check)."
        )
    })
}

/// Public entry point for every GPU test in this crate.
pub fn require_gpu(label: &str) -> (wgpu::Device, wgpu::Queue) {
    require_gpu_with(label, Backends::all())
}
