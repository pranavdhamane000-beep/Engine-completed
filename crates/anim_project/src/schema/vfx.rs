//! VFX scene components (spec §29, WP14).
//!
//! The AUTHORED data of the cinematic VFX pipeline: emitter specifications,
//! stylized effect requests and post-effect requests.
//!
//! Everything here is saved project data. The simulation reads it; the
//! command layer mutates it. A post-effect request is serialized and
//! exported as part of the render configuration, and preset content is
//! snapshotted into the export bundle so later cache or file changes do not
//! alter a stored project.

use anim_core::{FramePos, NodeId};
use serde::{Deserialize, Serialize};

/// A particle emitter identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
)]
pub struct EmitterId(pub u64);

impl EmitterId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// A stylized effect identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
)]
pub struct StylizedEffectId(pub u64);

impl StylizedEffectId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// A post effect identifier.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
)]
pub struct PostEffectId(pub u64);

impl PostEffectId {
    pub fn from_u64(v: u64) -> Self {
        Self(v)
    }
}

/// The kind of stylized effect (spec §29 Stylized effects).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum StylizedEffectKind {
    /// A motion-blurred afterimage.
    Smear,
    /// A contact burst.
    ImpactFlash,
    /// Camera-facing radial lines.
    SpeedLines,
    /// A weapon-tip ribbon.
    SwordTrail,
    /// An expanding impact ring.
    Shockwave,
}

/// The kind of post effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PostEffectKind {
    /// Screen-space motion blur.
    MotionBlur,
    /// Threshold bloom.
    Bloom,
    /// The tone map (WP06-owned transfer stays last).
    ToneMap,
    /// A neutral colour grade.
    NeutralGrade,
    /// The manual transfer encode.
    Transfer,
}

/// An authored particle emitter (spec §29 Data structures).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmitterSpec {
    pub id: EmitterId,
    /// The emitter position in world space.
    pub position: [f32; 3],
    /// The emission rate in particles per second.
    pub rate: f64,
    /// The particle lifetime in seconds.
    pub life_seconds: f64,
    /// The preset name (resolved through the preset registry).
    pub preset: String,
    /// The span the emitter is active over.
    pub span: (FramePos, FramePos),
    /// The node the emitter follows, if any.
    pub follow: Option<NodeId>,
    /// The maximum particle count.
    pub max_particles: usize,
}

impl Default for EmitterSpec {
    fn default() -> Self {
        Self {
            id: EmitterId::from_u64(1),
            position: [0.0, 0.0, 0.0],
            rate: 60.0,
            life_seconds: 1.0,
            preset: "default".into(),
            span: (FramePos::from_f64(0.0), FramePos::from_f64(240.0)),
            follow: None,
            max_particles: 1024,
        }
    }
}

impl EmitterSpec {
    /// Validate the authored emitter.
    pub fn validate(&self) -> Result<(), String> {
        if self.rate <= 0.0 {
            return Err(format!("emitter rate must be positive: {}", self.rate));
        }
        if self.life_seconds <= 0.0 {
            return Err(format!("emitter life must be positive: {}", self.life_seconds));
        }
        if self.preset.is_empty() {
            return Err("emitter preset must not be empty".into());
        }
        if self.max_particles == 0 {
            return Err("emitter max_particles must be positive".into());
        }
        if self.span.1.to_f64() < self.span.0.to_f64() {
            return Err("emitter span is inverted".into());
        }
        Ok(())
    }
}

/// An authored stylized effect request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StylizedEffectRequest {
    pub id: StylizedEffectId,
    pub kind: StylizedEffectKind,
    /// The span the effect is visible over.
    pub span: (FramePos, FramePos),
    /// The effect parameters (kind-specific).
    pub parameters: Vec<f32>,
    /// The priority — higher wins when requests overlap.
    pub priority: i16,
}

impl StylizedEffectRequest {
    /// Validate the authored request.
    pub fn validate(&self) -> Result<(), String> {
        if self.span.1.to_f64() < self.span.0.to_f64() {
            return Err("stylized effect span is inverted".into());
        }
        if self.parameters.iter().any(|p| !p.is_finite()) {
            return Err("stylized effect parameters must be finite".into());
        }
        Ok(())
    }
}

/// An authored post-effect request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostEffectRequest {
    pub id: PostEffectId,
    pub kind: PostEffectKind,
    /// The canonical execution order (lower runs first).
    pub order: u16,
    /// The span the effect is enabled over.
    pub span: (FramePos, FramePos),
    /// The effect parameters.
    pub parameters: Vec<f32>,
}

impl PostEffectRequest {
    /// Validate the authored request.
    pub fn validate(&self) -> Result<(), String> {
        if self.span.1.to_f64() < self.span.0.to_f64() {
            return Err("post effect span is inverted".into());
        }
        if self.parameters.iter().any(|p| !p.is_finite()) {
            return Err("post effect parameters must be finite".into());
        }
        Ok(())
    }
}

/// The maximum number of simultaneously enabled post effects (spec §29
/// Post chain: "cap enabled effects at the documented maximum").
pub const MAX_ENABLED_POST_EFFECTS: usize = 8;

/// A reusable cinematic effect template (spec §29 RegisterCinematicEffect).
///
/// A template is a named, reusable bundle of a stylized effect kind and its
/// parameters. The scene registers templates by name; a request references
/// one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CinematicEffect {
    /// The registered name.
    pub name: String,
    pub kind: StylizedEffectKind,
    /// The kind-specific parameters.
    pub parameters: Vec<f32>,
    /// How long the effect lives, in frames.
    pub duration_frames: u32,
}

impl CinematicEffect {
    /// Validate the authored template.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.is_empty() {
            return Err("cinematic effect name must not be empty".into());
        }
        if self.parameters.iter().any(|p| !p.is_finite()) {
            return Err("cinematic effect parameters must be finite".into());
        }
        if self.duration_frames == 0 {
            return Err("cinematic effect duration must be positive".into());
        }
        Ok(())
    }
}

/// An authored intensity curve over frames (spec §29 SetVfxIntensityCurve).
///
/// The curve is a list of keys; the value is linearly interpolated and the
/// tails are held.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct IntensityCurve {
    /// The keys in ascending frame order: (frame, intensity).
    pub keys: Vec<(FramePos, f32)>,
}

impl IntensityCurve {
    /// A curve with a single key.
    pub fn constant(value: f32) -> Self {
        Self { keys: vec![(FramePos::from_f64(0.0), value)] }
    }

    /// Insert a key, keeping the ascending frame order.
    pub fn insert(&mut self, at: FramePos, value: f32) {
        self.keys.retain(|(f, _)| *f != at);
        self.keys.push((at, value));
        self.keys.sort_by(|a, b| a.0.to_f64().total_cmp(&b.0.to_f64()));
    }

    /// The intensity at a frame.
    ///
    /// Before the first key the first value is held; after the last key the
    /// last value is held. An empty curve is 0.
    pub fn evaluate(&self, at: FramePos) -> f32 {
        if self.keys.is_empty() {
            return 0.0;
        }
        let t = at.to_f64();
        let first = self.keys[0];
        if t <= first.0.to_f64() {
            return first.1;
        }
        let last = self.keys[self.keys.len() - 1];
        if t >= last.0.to_f64() {
            return last.1;
        }
        for w in self.keys.windows(2) {
            let (f0, v0) = w[0];
            let (f1, v1) = w[1];
            let a = f0.to_f64();
            let b = f1.to_f64();
            if t >= a && t < b {
                let u = if b > a { (t - a) / (b - a) } else { 0.0 };
                return v0 + (v1 - v0) * u as f32;
            }
        }
        last.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_emitter_validates() {
        assert!(EmitterSpec::default().validate().is_ok());
    }

    #[test]
    fn an_invalid_emitter_is_rejected() {
        let zero_rate = EmitterSpec { rate: 0.0, ..EmitterSpec::default() };
        assert!(zero_rate.validate().is_err());
        let empty_preset = EmitterSpec { preset: String::new(), ..EmitterSpec::default() };
        assert!(empty_preset.validate().is_err());
        let zero_capacity = EmitterSpec { max_particles: 0, ..EmitterSpec::default() };
        assert!(zero_capacity.validate().is_err());
    }

    #[test]
    fn an_inverted_span_is_rejected() {
        let e = EmitterSpec {
            span: (FramePos::from_f64(10.0), FramePos::from_f64(0.0)),
            ..EmitterSpec::default()
        };
        assert!(e.validate().is_err());
    }

    #[test]
    fn a_stylized_request_validates() {
        let request = StylizedEffectRequest {
            id: StylizedEffectId::from_u64(1),
            kind: StylizedEffectKind::ImpactFlash,
            span: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
            parameters: vec![1.0, 2.0],
            priority: 0,
        };
        assert!(request.validate().is_ok());
    }

    #[test]
    fn non_finite_parameters_are_rejected() {
        let request = StylizedEffectRequest {
            id: StylizedEffectId::from_u64(1),
            kind: StylizedEffectKind::Smear,
            span: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
            parameters: vec![f32::NAN],
            priority: 0,
        };
        assert!(request.validate().is_err());
    }

    #[test]
    fn a_post_request_validates() {
        let request = PostEffectRequest {
            id: PostEffectId::from_u64(1),
            kind: PostEffectKind::Bloom,
            order: 1,
            span: (FramePos::from_f64(0.0), FramePos::from_f64(10.0)),
            parameters: vec![0.5],
        };
        assert!(request.validate().is_ok());
    }

    #[test]
    fn the_intensity_curve_interpolates_and_holds_the_tails() {
        let mut curve = IntensityCurve::default();
        curve.insert(FramePos::from_f64(0.0), 0.0);
        curve.insert(FramePos::from_f64(10.0), 1.0);
        assert!((curve.evaluate(FramePos::from_f64(5.0)) - 0.5).abs() < 1e-6);
        assert!(curve.evaluate(FramePos::from_f64(-5.0)).abs() < 1e-6);
        assert!((curve.evaluate(FramePos::from_f64(20.0)) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn an_empty_intensity_curve_is_zero() {
        assert!(IntensityCurve::default().evaluate(FramePos::from_f64(5.0)).abs() < 1e-12);
    }

    #[test]
    fn a_cinematic_effect_validates() {
        let effect = CinematicEffect {
            name: "impact_ring".into(),
            kind: StylizedEffectKind::Shockwave,
            parameters: vec![1.0],
            duration_frames: 12,
        };
        assert!(effect.validate().is_ok());
        let mut bad = effect.clone();
        bad.duration_frames = 0;
        assert!(bad.validate().is_err());
        let mut bad = effect;
        bad.name = String::new();
        assert!(bad.validate().is_err());
    }
}
