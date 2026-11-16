//! WP22 Tier 3 (ADR-0023) control pair for `tests/gpu_device.rs`.
//!
//! The defect this retires: every GPU test in this crate used to start with
//!
//! ```text
//! let Some((device, queue)) = gpu() else {
//!     eprintln!("no GPU adapter; skipping golden");
//!     return;
//! };
//! ```
//!
//! which is an UNCONDITIONAL PASS on any machine without an adapter. Measured
//! red on this commit's baseline: planting an unavailable backend set in
//! `golden.rs`'s copy made the whole G5 suite report
//! `8 passed; 0 failed; finished in 0.01s` with no device, no render pass and
//! no readback. The workspace gate number cannot distinguish that run from a
//! real one, which is exactly what the negative control below pins.

#[path = "support/gpu_device.rs"]
mod gpu_device;

use gpu_device::{require_gpu, require_gpu_with, try_gpu};
use wgpu::Backends;

/// A backend set with no adapter available must produce `None` from the
/// acquisition helper. Without this, the panic under test could be
/// unconditional and every control below would still pass.
///
/// `BROWSER_WEBGPU` is never available to a native Windows build, so this is
/// a stable way to request an adapter set that cannot resolve.
#[test]
fn unavailable_backend_set_produces_no_device() {
    assert!(
        try_gpu("gpu_adapter_gate.unavailable", Backends::BROWSER_WEBGPU).is_none(),
        "BROWSER_WEBGPU unexpectedly resolved to a device on a native target: \
         the negative control no longer forces the no-adapter path"
    );
}

/// NEGATIVE CONTROL: the same condition that used to return `None` (and let
/// the caller `return` green) must now abort the test with an explicit
/// message. This is the checker-proves-it-can-fail half of the pair.
#[test]
fn no_adapter_is_a_hard_failure_not_a_silent_pass() {
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let outcome = std::panic::catch_unwind(|| {
        require_gpu_with("gpu_adapter_gate.negative_control", Backends::BROWSER_WEBGPU)
    });
    std::panic::set_hook(previous_hook);

    let payload = outcome.expect_err(
        "require_gpu_with returned a device for a backend set that has none: \
         the no-adapter refusal has been neutered, so GPU goldens can go \
         green without pixels again (ADR-0023)",
    );
    let message = payload
        .downcast_ref::<String>()
        .expect("require_gpu_with panics with a String message");
    assert!(
        message.contains("no GPU adapter") && message.contains("wp00_gpu"),
        "refusal message must name the missing adapter and the probe that \
         explains it, got: {message}"
    );
}

/// POSITIVE CONTROL: the refusal must not have become unconditional. The
/// real adapter on this machine still yields a device and a queue that accept
/// work, so `require_gpu` passing means a device was actually acquired.
#[test]
fn real_adapter_still_yields_a_usable_device() {
    let (device, queue) = require_gpu("gpu_adapter_gate.positive");

    assert!(
        device.limits().max_texture_dimension_2d > 0,
        "acquired a device with no texture limits - not a real adapter"
    );

    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gpu_adapter_gate.submit_probe"),
        size: 16,
        usage: wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buffer, 0, &[0xA5u8; 16]);
    queue.submit([]);
}
