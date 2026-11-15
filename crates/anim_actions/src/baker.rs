//! The mechanic baker (spec §42).
//!
//! Application pipeline:
//! 1. validate character, clip and prop requirements,
//! 2. calculate rational phase durations,
//! 3. sample required animation layers,
//! 4. resample to canonical FramePos,
//! 5. generate root motion and IK/contact proposals,
//! 6. apply bounded corrections,
//! 7. produce editable channel writes,
//! 8. record provenance.
//!
//! The baker NEVER mutates the project: it returns a [`BakeResult`], and
//! [`apply_bake`] writes it into the document as ordinary keyframe data.

use crate::error::{ActionError, ActionResult};
use crate::layers;
use crate::overrides;
use crate::params;
use crate::phases;
use crate::resample::{self, GridSample};
use crate::root_motion;
use crate::template::MechanicTemplate;
use crate::types::{
    BakeResult, ChannelWrite, DiagnosticCode, DiagnosticSeverity, MechanicDiagnostic,
    MechanicInstance, ParamsMap,
};
use anim_assets::ContentHash;
use anim_core::{FramePos, Rational};
use anim_project::property::PropertyKey;
use anim_project::ProjectDocument;
use std::collections::BTreeMap;

/// The hash domain of a bake result.
pub const BAKE_HASH_DOMAIN: &str = "anim_engine/mechanic_bake_v1";

/// The name of the parameter carrying the total duration (in frames).
pub const DURATION_PARAM: &str = "duration";

/// Bake one mechanic instance's data.
///
/// The output is ORDINARY scene keyframe data: no hidden animation track,
/// no special-cased "AI animation" channel.
pub fn bake_mechanic(
    template: &MechanicTemplate,
    params: &ParamsMap,
    context: &crate::types::BakeContext,
) -> ActionResult<BakeResult> {
    // 1. The template must be well formed.
    template.validate()?;

    // 2. The parameters are resolved (clamped, quantized, reported).
    let resolved = params::resolve(template, params)?;
    let mut diagnostics = resolved.diagnostics.clone();

    // 3. Preflight: the required bones and clips must exist BEFORE any
    //    sampling happens.
    for bone in &template.required_bones {
        if bone.required && !context.rig.iter().any(|b| b == &bone.name) {
            return Err(ActionError::MissingBone(bone.name.clone()));
        }
    }
    for layer in &template.required_layers {
        if layer.required && !context.clips.contains_key(&layer.clip) {
            return Err(ActionError::MissingClip(layer.clip.clone()));
        }
    }

    // 4. The rational phase durations.
    let total_frames = resolved
        .int(template.param_by_name(DURATION_PARAM).map(|p| p.id).ok_or_else(|| {
            ActionError::InvalidTemplate(format!(
                "the template declares no '{DURATION_PARAM}' parameter"
            ))
        })?)
        .unwrap_or(0);
    let phases = phases::allocate(&template.phases, total_frames)?;

    // 5. The layers are sampled in the fixed slot order.
    let ordered = layers::ordered_layers(&template.required_layers);
    let mut samples: BTreeMap<String, Vec<GridSample>> = BTreeMap::new();
    let mut frame = 0i64;
    while frame < total_frames {
        let phase = match phases::phase_at(&phases, frame) {
            Some(p) => p,
            None => break,
        };
        let local = Rational::new((frame - phase.start.frame()) as i128, 1)
            .unwrap_or_else(|_| Rational::zero());
        let mut accumulated: BTreeMap<String, f64> = BTreeMap::new();
        for layer in &ordered {
            let clip = match context.clips.get(&layer.clip) {
                Some(c) => c,
                None => continue,
            };
            // A clamped clip cannot cover the requested phase — the bake
            // fails instead of extrapolating. The answer is checked by
            // `check_clip_frames` (the pre-fix code discarded the
            // `available` count it computed — ADR-0022 T2.a).
            {
                let need = Rational::new(phase.frames() as i128, 1)
                    .unwrap_or_else(|_| Rational::zero());
                let available = clip.usable_frames(need);
                resample::check_clip_frames(&layer.clip, available, phase.frames().max(0))?;
            }
            let weight = layers::layer_weight(layer, &resolved);
            let values = layers::sample_clip(clip, local);
            for (channel, value) in values {
                let base = accumulated
                    .get(&channel)
                    .copied()
                    .or_else(|| context.base_values.get(&channel).copied())
                    .unwrap_or(0.0);
                let blended = layers::blend_value(base, value, weight, layer.blend);
                accumulated.insert(channel, blended);
            }
        }
        let time = frame_time(context.anchor, frame);
        for (channel, value) in accumulated {
            samples.entry(channel).or_default().push(GridSample { time, value });
        }
        frame += 1;
    }

    // 6. The samples are resampled onto the project grid. The series times
    //    are anchor-RELATIVE seconds (frame_time), the grid is 0..duration,
    //    and `add_offset` puts them in document time EXACTLY ONCE.
    let mut keys: Vec<ChannelWrite> = Vec::new();
    for (channel, series) in &samples {
        let grid = resample::resample_to_grid(series, 0, total_frames);
        for sample in grid {
            let time = add_offset(context.anchor, sample.time);
            keys.push(ChannelWrite {
                node: context.character,
                property: crate::types::action_property(channel),
                time,
                value: anim_project::property::PropertyValue::Float(sample.value),
                easing: anim_project::property::Easing::Linear,
                instance: context.instance,
            });
        }
    }
    keys.sort_by(|a, b| a.property.cmp(&b.property).then(a.time.cmp(&b.time)));

    // 7. The root motion and the override proposals.
    let root = root_motion::integrate(
        &template.root_motion,
        &phases,
        context.frame_rate,
        context.anchor,
    )?;
    let plan = overrides::generate(
        template,
        &resolved,
        &phases,
        &context.current_positions,
        context.correction_cap,
    );
    diagnostics.extend(plan.diagnostics.clone());

    // 8. Optional layers that are missing are reported, not fatal.
    for layer in &template.required_layers {
        if !layer.required && !context.clips.contains_key(&layer.clip) {
            diagnostics.push(MechanicDiagnostic::simple(
                DiagnosticCode::MissingClip,
                DiagnosticSeverity::Info,
                format!("optional clip {} is missing and was skipped", layer.clip),
            ));
        }
    }

    Ok(BakeResult {
        keys,
        ik_overrides: plan.ik_overrides,
        contact_locks: plan.contact_locks,
        root_motion: root,
        phases,
        diagnostics,
    })
}

/// The digest of a bake result.
///
/// The digest covers every generated artifact, so two bakes of the same
/// inputs produce the same digest — and any difference shows up.
/// FALLIBLE by design (ADR-0022 T2.a): a serialization failure hashes
/// NOTHING meaningful, and the previous `unwrap_or_default()` let distinct
/// broken bakes share the empty-bytes digest.
pub fn bake_digest(bake: &BakeResult) -> ActionResult<ContentHash> {
    let bytes = serde_json::to_vec(bake)
        .map_err(|e| ActionError::SerializationFailed(e.to_string()))?;
    Ok(ContentHash(anim_core::domain_hash(BAKE_HASH_DOMAIN, &bytes)))
}

/// Write a bake into the document as ordinary keyframe data.
///
/// The keys land in the node's property tracks — the animator edits them
/// like any other key. The provenance is recorded in the scene's bake
/// records.
pub fn apply_bake(
    instance: &MechanicInstance,
    bake: &BakeResult,
    document: &mut ProjectDocument,
) -> ActionResult<anim_project::schema::actions::BakeRecord> {
    let scene_id = {
        let mut found = None;
        for (id, scene) in &document.scenes {
            if scene.nodes.contains_key(&instance.character) {
                found = Some(*id);
                break;
            }
        }
        found.ok_or_else(|| ActionError::InstanceNotFound(instance.id.0.to_string()))?
    };
    let scene = document
        .scenes
        .get_mut(&scene_id)
        .ok_or_else(|| ActionError::InstanceNotFound(instance.id.0.to_string()))?;

    for key in &bake.keys {
        let node = scene
            .nodes
            .get_mut(&key.node)
            .ok_or_else(|| ActionError::MissingBone(key.node.0.to_string()))?;
        let track = node.properties.entry(key.property.clone()).or_default();
        track.upsert_key(PropertyKey {
            time: key.time,
            value: key.value.clone(),
            easing: key.easing,
        });
    }

    let record = anim_project::schema::actions::BakeRecord {
        instance: instance.id,
        template: instance.template,
        template_revision: instance.template_revision,
        digest: bake_digest(bake)?,
        keys: bake.keys.clone(),
        root_motion: bake.root_motion.clone(),
        // Algorithm versions are RECORDED (ADR-0022 T2.a): a version bump
        // must invalidate stored bakes, which is impossible while the
        // versions live only in code.
        mixer_version: crate::layers::POSE_MIXER_VERSION,
        root_motion_version: crate::root_motion::ROOT_MOTION_ALGORITHM_VERSION,
    };
    scene.bake_records.insert(instance.id, record.clone());
    Ok(record)
}

/// The absolute time of a frame relative to the anchor.
fn frame_time(anchor: FramePos, frame: i64) -> Rational {
    let offset = frame - anchor.frame();
    Rational::new(offset as i128, 1).unwrap_or_else(|_| Rational::zero())
}

/// Add the anchor offset to a relative time.
fn add_offset(anchor: FramePos, time: Rational) -> Rational {
    let offset = anchor.frame() as i128;
    time.checked_add(Rational::new(offset, 1).unwrap_or_else(|_| Rational::zero()))
        .unwrap_or_else(|_| Rational::zero())
}
