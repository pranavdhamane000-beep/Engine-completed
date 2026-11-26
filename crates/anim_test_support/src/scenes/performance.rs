use std::collections::BTreeMap;

use anim_assets::{AssetKind, AssetManifestEntry, ContentHash};
use anim_core::{AssetId, EventDefinitionId, FramePos, NodeId, Rational};
use anim_project::property::PROPERTY_CAMERA;
use anim_project::schema::camera::{AuthoredCamera, CameraKey, ProjectionMode};
use anim_project::schema::dialogue::{
    CueSource, DialogueLine, StableId, VisemeCue, VisemeId,
};
use anim_project::{
    Easing, EventDefinition, EventKind, NodeData, ProjectDocument, PropertyKey,
    PropertyTrack, PropertyValue, SceneData,
};
use anim_scene::hierarchy::{
    PROPERTY_OPACITY, PROPERTY_ROTATION, PROPERTY_SCALE_X, PROPERTY_SCALE_Y,
    PROPERTY_TRANSLATION_X, PROPERTY_TRANSLATION_Y, PROPERTY_Z,
};

use super::{frame_time, hash_bytes, SceneContent};

type Objects = Vec<(ContentHash, Vec<u8>)>;
type Color = [u8; 4];

const INK: Color = [36, 38, 63, 255];
const SKIN: Color = [253, 185, 142, 255];
const GOLD: Color = [255, 205, 86, 255];
const CYAN: Color = [37, 222, 225, 255];
const ROSE: Color = [237, 75, 128, 255];
const CLEAR: Color = [0; 4];

fn id(index: u128) -> NodeId {
    NodeId::from_u128(0xbce0_0000_0000_0000_0000_0000_0000_0000 + index)
}

fn frame(n: i64) -> FramePos {
    FramePos::new(n, Rational::zero()).unwrap()
}

struct Shot<'a> {
    document: &'a mut ProjectDocument,
    scene: SceneData,
    objects: Objects,
}

impl Shot<'_> {
    fn asset(
        &mut self,
        index: u128,
        name: &str,
        kind: AssetKind,
        bytes: Vec<u8>,
    ) -> AssetId {
        let asset = AssetId::from_u128(index);
        let hash = hash_bytes(&bytes);
        self.document
            .assets
            .insert(
                AssetManifestEntry::new(
                    asset,
                    hash,
                    bytes.len() as u64,
                    kind,
                    1,
                    vec![],
                    name.into(),
                )
                .unwrap(),
            )
            .unwrap();
        self.objects.push((hash, bytes));
        asset
    }

    fn image(
        &mut self,
        index: u128,
        name: &str,
        draw: impl Fn(i32, i32) -> Color,
    ) -> AssetId {
        let mut pixels = Vec::new();
        for y in 0..32 {
            for x in 0..32 {
                pixels.extend_from_slice(&draw(x, y));
            }
        }
        self.asset(index, name, AssetKind::Image, crate::png::png_rgba8(32, 32, &pixels))
    }

    fn node(
        &mut self,
        index: u128,
        name: &str,
        parent: Option<u128>,
        asset: Option<AssetId>,
        pose: &[(&str, f64)],
    ) {
        let properties = pose
            .iter()
            .map(|&(key, value)| {
                (key.into(), PropertyTrack::new(Some(PropertyValue::Float(value))))
            })
            .collect();
        self.scene.nodes.insert(
            id(index),
            NodeData { name: name.into(), parent: parent.map(id), asset, properties },
        );
    }

    fn animate(
        &mut self,
        index: u128,
        property: &str,
        easing: Easing,
        keys: &[(i64, f64)],
    ) {
        let mut track = PropertyTrack::new(None);
        for &(at, value) in keys {
            track.upsert_key(PropertyKey {
                time: frame_time((24, 1), at),
                value: PropertyValue::Float(value),
                easing,
            });
        }
        self.scene
            .nodes
            .get_mut(&id(index))
            .unwrap()
            .properties
            .insert(property.into(), track);
    }

    fn event(
        &mut self,
        name: &str,
        source: u128,
        kind: EventKind,
        asset: Option<AssetId>,
        times: &[i64],
    ) {
        self.scene.events.insert(
            EventDefinitionId::from_u128(self.scene.events.len() as u128 + 1),
            EventDefinition {
                name: name.into(),
                source: id(source),
                kind,
                asset,
                priority: 0,
                times: times.iter().map(|&at| frame_time((24, 1), at)).collect(),
                params: BTreeMap::new(),
            },
        );
    }

    fn camera(
        &mut self,
        index: u128,
        projection: ProjectionMode,
        keys: &[(i64, [f32; 3])],
    ) {
        self.node(index, "camera", None, None, &[]);
        self.scene.nodes.get_mut(&id(index)).unwrap().properties.insert(
            PROPERTY_CAMERA.into(),
            PropertyTrack::new(Some(PropertyValue::Bool(true))),
        );
        self.scene.authored_cameras.insert(
            id(index),
            AuthoredCamera {
                plan: None,
                projection,
                ortho_height: Rational::new(5, 1).unwrap(),
                near: 0.1,
                far: 100.0,
                close_up: false,
                movement: None,
                keys: keys
                    .iter()
                    .map(|&(at, position)| CameraKey {
                        at: frame(at),
                        position,
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        roll: 0.0,
                        fov_vertical: Rational::new(56, 1).unwrap(),
                        easing: Easing::Smooth,
                    })
                    .collect(),
            },
        );
    }
}

fn head(x: i32, y: i32, close_up: bool) -> Color {
    let radius = (x - 16).pow(2) + (y - 16).pow(2);
    if radius > 200 {
        return CLEAR;
    }
    if radius > 171 || y < 10 + x / 7 || (y == 15 && (8..13).contains(&x)) {
        return INK;
    }
    if (x - 12).pow(2) + (y - 17).pow(2) < 4 || (x - 21).pow(2) + (y - 17).pow(2) < 4 {
        return INK;
    }
    if close_up && (x - 22).abs() + (y - 22).abs() < 5 {
        return CYAN;
    }
    if close_up && (x - 16).pow(2) + (y - 24).pow(2) < 8 {
        return INK;
    }
    SKIN
}

fn hands_face(shot: &mut Shot<'_>) {
    use anim_project::schema::face_data::FacePartBinding;
    use anim_project::schema::face_override::{
        CelRef, DeformMask, FaceCelBlend, FaceCelLayer, FaceCelOverride, FaceKey,
        OverrideId,
    };
    use anim_project::schema::face_rig::FaceZone;
    use anim_project::schema::face_timeline::FaceKeyframe;

    let portrait = shot.image(1, "portrait.png", |x, y| head(x, y, false));
    let mouth = shot.image(2, "mouth.png", |x, y| {
        if (x - 16).pow(2) + 4 * (y - 16).pow(2) < 27 {
            ROSE
        } else {
            CLEAR
        }
    });
    let palm = shot.image(3, "palm.png", |x, y| {
        if (x - 16).pow(2) + (y - 16).pow(2) < 110
            || ((8..16).contains(&x) && (6..26).contains(&y))
        {
            SKIN
        } else {
            CLEAR
        }
    });
    let digit = shot.image(4, "finger.png", |x, y| {
        if (15..29).contains(&x) && (13..19).contains(&y) {
            GOLD
        } else {
            CLEAR
        }
    });
    shot.image(5, "surprised-close-up.png", |x, y| head(x, y, true));

    shot.node(
        1,
        "head",
        None,
        Some(portrait),
        &[(PROPERTY_TRANSLATION_X, -1.1), (PROPERTY_SCALE_X, 1.9), (PROPERTY_SCALE_Y, 1.9)],
    );
    shot.node(
        2,
        "mouth",
        Some(1),
        Some(mouth),
        &[
            (PROPERTY_TRANSLATION_Y, 0.34),
            (PROPERTY_SCALE_X, 0.54),
            (PROPERTY_SCALE_Y, 0.54),
            (PROPERTY_Z, 0.1),
        ],
    );
    shot.node(3, "palm", None, Some(palm), &[(PROPERTY_TRANSLATION_X, 0.85)]);
    shot.node(4, "index proximal", Some(3), Some(digit), &[(PROPERTY_TRANSLATION_X, 0.16)]);
    shot.node(5, "index distal", Some(4), Some(digit), &[(PROPERTY_TRANSLATION_X, 0.35)]);
    shot.animate(4, PROPERTY_ROTATION, Easing::Step, &[(0, 0.25), (24, -0.65), (48, 0.25)]);
    shot.animate(5, PROPERTY_ROTATION, Easing::Step, &[(0, 0.0), (24, -0.75), (48, 0.0)]);
    shot.camera(
        6,
        ProjectionMode::Perspective,
        &[(0, [0.0, 0.0, -4.5]), (40, [-1.2, 0.0, -2.4]), (60, [0.0, 0.0, -4.5])],
    );
    shot.event("open hand", 3, EventKind::Note, None, &[0, 48]);
    shot.event("curl index", 4, EventKind::Note, None, &[24]);
    shot.event("surprised close-up", 1, EventKind::Note, None, &[40]);

    let face = &mut shot.document.face;
    face.rig = Some(anim_character::face::rig::canonical_rig());
    face.target_node = Some(id(1));
    face.parts.push(FacePartBinding { node: id(2), mask_bit: 0, zone: FaceZone::Jaw });
    face.dialogue.push(dialogue(8, 28));
    let jaw = anim_character::face::channels::channel_id("jaw_open").unwrap();
    for (at, value) in [(0, 0.0), (29, 0.0), (36, 0.8), (40, 0.8), (46, 0.0)] {
        face.timeline.insert_key(FaceKeyframe {
            tick: frame(at),
            channel: jaw,
            value,
            ease: Easing::Linear,
        });
    }
    let surprise =
        anim_character::face::channels::channel_id("expression_surprise").unwrap();
    face.timeline.insert_key(FaceKeyframe {
        tick: frame(0),
        channel: surprise,
        value: 0.0,
        ease: Easing::Step,
    });
    face.timeline.insert_key(FaceKeyframe {
        tick: frame(40),
        channel: surprise,
        value: 0.75,
        ease: Easing::Step,
    });
    face.timeline.insert_key(FaceKeyframe {
        tick: frame(41),
        channel: surprise,
        value: 0.0,
        ease: Easing::Step,
    });
    let key = FaceKey { jaw: 3, ..FaceKey::simple(surprise.0 - 40, 3, 0) };
    let cel = CelRef("surprised-close-up.png".into());
    face.cels.insert(key, cel.clone());
    face.insert_override(FaceCelOverride {
        id: OverrideId::from_u64(1),
        range: (frame(40), frame(40)),
        key,
        cel,
        layer: FaceCelLayer::Full,
        blend: FaceCelBlend::Replace,
        cull_mask: DeformMask::ALL,
        priority: 1,
    });
}

fn dialogue(start: i64, end: i64) -> DialogueLine {
    DialogueLine {
        text: "Ah!".into(),
        phonetic: Some("AH".into()),
        start: frame(start),
        end: frame(end),
        mood: None,
        cues: vec![VisemeCue {
            id: StableId::from_u64(1),
            viseme: VisemeId::from_u8(1),
            start: frame(start),
            end: frame(end),
            strength: 1.0,
            source: CueSource::Manual,
        }],
    }
}

fn prop_socket(shot: &mut Shot<'_>) {
    let glove = shot.image(1, "glove.png", |x, y| {
        if (x - 16).pow(2) + (y - 16).pow(2) < 60 {
            GOLD
        } else {
            CLEAR
        }
    });
    let prop = shot.image(2, "practice-prop.png", |x, y| {
        if (3..28).contains(&x) && (14..18).contains(&y) {
            if x < 10 {
                INK
            } else {
                CYAN
            }
        } else if (8..11).contains(&x) && (10..22).contains(&y) {
            ROSE
        } else {
            CLEAR
        }
    });
    shot.node(1, "hand", None, Some(glove), &[]);
    shot.node(2, "hand grip socket", Some(1), None, &[(PROPERTY_TRANSLATION_X, 0.19)]);
    shot.node(
        3,
        "practice prop",
        Some(2),
        Some(prop),
        &[(PROPERTY_TRANSLATION_X, 0.203125)],
    );
    shot.node(4, "prop tip emitter", Some(3), None, &[(PROPERTY_TRANSLATION_X, 0.359375)]);
    shot.animate(
        1,
        PROPERTY_TRANSLATION_X,
        Easing::Smooth,
        &[(0, -0.65), (26, -0.35), (39, 0.25)],
    );
    shot.animate(
        1,
        PROPERTY_ROTATION,
        Easing::Smooth,
        &[(0, -0.7), (24, 1.5), (37, -0.9), (52, -0.45)],
    );
    shot.event("draw", 3, EventKind::Note, None, &[8]);
    shot.event("grip set", 2, EventKind::Note, None, &[16]);
    shot.event("swing trail", 4, EventKind::Spawn, None, &(24..38).collect::<Vec<_>>());
    shot.event("recover", 1, EventKind::Note, None, &[48]);
    shot.scene.emitters.insert(
        id(4),
        anim_core::EmitterSettings {
            spawn_rate: 0.0,
            initial_speed: 0.0,
            lifetime_ticks: 9,
            size: 0.085,
        },
    );
    enable_event_emitter(shot, 4);
}

fn enable_event_emitter(shot: &mut Shot<'_>, node: u128) {
    shot.scene.nodes.get_mut(&id(node)).unwrap().properties.insert(
        anim_project::property::PROPERTY_EVENT_EMITTER.into(),
        PropertyTrack::new(Some(PropertyValue::Bool(true))),
    );
}

/// Build a short synthetic voice cue from harmonics of a low pitched voiced AH.
/// Integer waves and a fixed envelope keep the authored WAV portable.
fn vowel_wav() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(
        &mut out,
        hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for n in 0..24_000i32 {
        let voice =
            |period: i32| (period / 4 - (n % period - period / 2).abs()) * 400 / period;
        let envelope = n.min(24_000 - n).min(2_000);
        let sample =
            ((voice(400) * 7 + voice(66) * 5 + voice(44) * 3) * envelope / 2_000) as i16;
        writer.write_sample(sample).unwrap();
        writer.write_sample(sample).unwrap();
    }
    writer.finalize().unwrap();
    out.into_inner()
}

fn cinematic(shot: &mut Shot<'_>) {
    let sky = shot.image(1, "skyline.png", |x, y| {
        if y >= 20 - 3 * ((x / 5) % 3) {
            [55, 70, 105, 255]
        } else {
            [79, 109, 146, 255]
        }
    });
    let wall = shot.image(2, "screen.png", |x, y| {
        if (4..28).contains(&x) && (1..31).contains(&y) {
            if x % 6 == 3 {
                GOLD
            } else {
                [97, 58, 76, 255]
            }
        } else {
            CLEAR
        }
    });
    let portrait = shot.image(3, "reaction.png", |x, y| head(x, y, false));
    let coat = shot.image(4, "coat.png", |x, y| {
        if (x - 16).abs() <= 7 + y / 4 && y >= 5 {
            if (x - 17).abs() < 2 {
                GOLD
            } else {
                [49, 113, 144, 255]
            }
        } else {
            CLEAR
        }
    });
    let accessory = shot.image(5, "hanging-chime.png", |x, y| {
        if ((x - 16).abs() < 2 && y < 27) || (x - 16).pow(2) + (y - 24).pow(2) < 40 {
            GOLD
        } else {
            CLEAR
        }
    });
    let mouth = shot.image(6, "reaction-mouth.png", |x, y| {
        if (x - 16).pow(2) + 2 * (y - 16).pow(2) < 20 {
            ROSE
        } else {
            CLEAR
        }
    });
    let audio = shot.asset(7, "ah.wav", AssetKind::Audio, vowel_wav());

    shot.node(
        1,
        "distant skyline",
        None,
        Some(sky),
        &[(PROPERTY_Z, -4.0), (PROPERTY_SCALE_X, 22.0), (PROPERTY_SCALE_Y, 13.0)],
    );
    shot.node(
        2,
        "foreground screen",
        None,
        Some(wall),
        &[
            (PROPERTY_Z, 1.9),
            (PROPERTY_TRANSLATION_X, -2.2),
            (PROPERTY_SCALE_X, 1.6),
            (PROPERTY_SCALE_Y, 5.5),
        ],
    );
    shot.node(
        3,
        "coat",
        None,
        Some(coat),
        &[(PROPERTY_TRANSLATION_Y, 0.95), (PROPERTY_SCALE_X, 2.1), (PROPERTY_SCALE_Y, 1.7)],
    );
    shot.node(
        4,
        "head",
        None,
        Some(portrait),
        &[(PROPERTY_Z, 0.04), (PROPERTY_SCALE_X, 1.8), (PROPERTY_SCALE_Y, 1.8)],
    );
    shot.node(
        5,
        "mouth",
        Some(4),
        Some(mouth),
        &[
            (PROPERTY_Z, 0.1),
            (PROPERTY_TRANSLATION_Y, 0.34),
            (PROPERTY_SCALE_X, 0.62),
            (PROPERTY_SCALE_Y, 0.62),
        ],
    );
    shot.node(
        6,
        "chime upper",
        None,
        Some(accessory),
        &[(PROPERTY_TRANSLATION_X, 1.45), (PROPERTY_TRANSLATION_Y, -1.7)],
    );
    shot.node(
        7,
        "chime lower",
        None,
        Some(accessory),
        &[(PROPERTY_TRANSLATION_X, 1.65), (PROPERTY_TRANSLATION_Y, -0.15)],
    );
    shot.node(
        8,
        "spark origin",
        None,
        None,
        &[(PROPERTY_TRANSLATION_X, 1.1), (PROPERTY_TRANSLATION_Y, 0.6)],
    );
    shot.node(
        9,
        "distant window",
        None,
        Some(wall),
        &[(PROPERTY_Z, -3.5), (PROPERTY_TRANSLATION_X, 2.8), (PROPERTY_SCALE_Y, 3.0)],
    );
    shot.camera(
        10,
        ProjectionMode::Perspective,
        &[
            (0, [-1.4, 0.0, -6.0]),
            (80, [0.3, 0.0, -4.4]),
            (162, [0.35, 0.15, -4.0]),
            (239, [1.1, 0.05, -5.2]),
        ],
    );
    shot.animate(
        4,
        PROPERTY_TRANSLATION_Y,
        Easing::Smooth,
        &[(0, 0.25), (96, 0.34), (112, 0.2), (145, 0.27)],
    );
    shot.animate(
        9,
        PROPERTY_OPACITY,
        Easing::Smooth,
        &[(0, 0.65), (110, 1.0), (156, 0.55)],
    );
    shot.event("establish", 10, EventKind::Note, None, &[0]);
    shot.event("camera pushes in", 10, EventKind::Note, None, &[32]);
    shot.event("sparks", 8, EventKind::Spawn, None, &(84..98).collect::<Vec<_>>());
    shot.event("notice", 4, EventKind::Note, None, &[96]);
    shot.event("dialogue", 4, EventKind::Cue, Some(audio), &[104]);
    shot.event("settle", 7, EventKind::Note, None, &[136]);
    shot.event("camera drifts out", 10, EventKind::Note, None, &[162]);
    shot.event("end beat", 4, EventKind::Note, None, &[239]);

    shot.scene.emitters.insert(
        id(8),
        anim_core::EmitterSettings {
            spawn_rate: 0.0,
            initial_speed: 0.6,
            lifetime_ticks: 20,
            size: 0.12,
        },
    );
    enable_event_emitter(shot, 8);
    shot.scene.springs.insert(
        anim_core::SpringEdgeId::from_u128(1),
        anim_core::SpringEdge { a: id(6), b: id(7), rest_length: 0.72, stiffness: 18.0 },
    );
    let face = &mut shot.document.face;
    face.rig = Some(anim_character::face::rig::canonical_rig());
    face.target_node = Some(id(4));
    face.parts.push(anim_project::schema::face_data::FacePartBinding {
        node: id(5),
        mask_bit: 0,
        zone: anim_project::schema::face_rig::FaceZone::Jaw,
    });
    face.dialogue.push(dialogue(104, 116));
}

pub(super) fn author(
    document: &mut ProjectDocument,
    scene_id: anim_core::SceneId,
    content: SceneContent,
) -> Objects {
    let mut shot = Shot { document, scene: SceneData::default(), objects: Objects::new() };
    shot.scene.name = match content {
        SceneContent::HandsFace => {
            hands_face(&mut shot);
            "Hands and face"
        }
        SceneContent::PropSocket => {
            prop_socket(&mut shot);
            "Prop attachment"
        }
        SceneContent::Cinematic => {
            cinematic(&mut shot);
            "Cinematic reaction"
        }
        SceneContent::Bodies { .. } => unreachable!("body scenes have their own builder"),
    }
    .into();
    shot.document.scenes.insert(scene_id, shot.scene);
    shot.objects
}
