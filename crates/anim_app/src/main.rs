//! anim_app — application composition and orderly shutdown (spec 19.3 main.rs).
//!
//! winit owns the event loop; the router maps events to actions; the editor
//! session owns play state, ink and quality. Per decision D-11: NO automatic
//! GPU selection happens here. At startup the engine prints a plain reminder
//! listing the GPUs it can see by name and tells the user to make sure the
//! discrete GPU is the one rendering. The enumeration is display-only: it
//! never requests a device and never reorders or picks by device type.
//! A loaded project uses the operating system's adapter preference.
//!
//! Task 26: the preview is driven by the live editor session's document
//! revision and transport position. Edits, undos and asset changes rebuild
//! the playback session via `Preview::reload`. Paused redraws reuse a
//! revision-safe cache.
//!
//! Task 27: presents the rendered frame onto an `Arc<Window>` `wgpu::Surface`
//! via `present.wgsl`, handles resize/zero-size suspension and surface loss,
//! avoids spinning CPU when paused, and supports scene cycling (`PageUp`/`PageDown`),
//! seek (`Home`), step (`ArrowLeft`/`ArrowRight`), play/pause (`Space`), and
//! undo/redo (`Ctrl+Z` / `Ctrl+Shift+Z` / `Ctrl+Y`).

mod editor_ui;
mod preview;
pub mod settings;
pub mod win32_ink;
pub mod window;

use anim_editor::{EditorSession, SnapshotReader, Tool};
use editor_ui::{EditorUi, UiAction};
use preview::{PresentError, PresentOutcome};
use std::path::PathBuf;
use std::sync::Arc;
use window::{Action, AppEvent, WindowRouter};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Window, WindowId};

/// Display-only adapter listing for the startup reminder. Returns the
/// human-readable message; the caller prints it.
fn gpu_startup_reminder() -> Vec<String> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let adapters = instance.enumerate_adapters(wgpu::Backends::all());

    if adapters.is_empty() {
        return vec!["GPU startup notice: no graphics adapters enumerated.".into()];
    }

    let mut names: Vec<String> = adapters
        .iter()
        .map(|a| {
            let info = a.get_info();
            format!("{} ({:?}, {})", info.name, info.device_type, info.backend)
        })
        .collect();
    names.sort(); // display order only — never used to pick anything

    let mut lines =
        vec!["=== GPU reminder (no automatic selection, decision D-11) ===".into()];
    for (i, n) in names.iter().enumerate() {
        lines.push(format!("  [{}] {}", i + 1, n));
    }
    lines.push(
        "REMINDER: make sure the DISCRETE GPU (e.g. your NVIDIA GeForce RTX) is the one rendering:".into(),
    );
    lines.push("  - Windows: Settings > Display > Graphics > set this app / global preference to the dGPU".into());
    lines.push(
        "  - NVIDIA Control Panel: Manage 3D Settings > Preferred graphics processor"
            .into(),
    );
    lines.push(
        "The engine will simply use whatever adapter is active; the choice stays yours."
            .into(),
    );
    lines
}

struct PendingProject {
    path: PathBuf,
    scene: Option<anim_core::SceneId>,
}

/// The composed application (spec 19.5 step 10: orderly shutdown from the
/// editor session, transport paused, THEN the window closes).
struct App {
    router: WindowRouter,
    session: Option<EditorSession>,
    window: Option<Arc<Window>>,
    preview: Option<preview::Preview>,
    editor_ui: Option<EditorUi>,
    pending_project: Option<PendingProject>,
    /// Last revision the preview was built from.
    last_revision: Option<anim_core::Revision>,
    /// Last playback generation the preview was built from.
    last_generation: u64,
    /// Current keyboard modifier state (tracked via ModifiersChanged).
    modifiers: ModifiersState,
}

impl App {
    fn new(
        project: Option<PathBuf>,
        scene: Option<anim_core::SceneId>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (doc, pending_project) = if let Some(path) = project {
            let doc = anim_project::load_document(&path)?;
            (doc, Some(PendingProject { path, scene }))
        } else {
            let fps = anim_core::FrameRate::new(24, 1).expect("24 fps is a valid rational");
            (anim_project::ProjectDocument::new(fps), None)
        };
        let revision = doc.revision;
        let session = EditorSession::new(
            anim_commands::CommandProcessor::new(doc),
            0,
            16_666.0,
            Tool::Disabled,
        );
        Ok(Self {
            router: WindowRouter::new(),
            session: Some(session),
            window: None,
            preview: None,
            editor_ui: None,
            pending_project,
            last_revision: Some(revision),
            last_generation: 0,
            modifiers: ModifiersState::empty(),
        })
    }

    /// Orderly shutdown (spec 19.5 step 10): pause transport, release GPU/surface
    /// resources, drop session, then close window.
    fn shutdown_orderly(&mut self) {
        if let Some(session) = &self.session {
            session.transport_pause();
        }
        self.preview = None;
        self.editor_ui = None;
        self.session = None;
        if let Some(w) = self.window.take() {
            w.set_visible(false);
        }
    }

    /// Check whether the document changed since the last render and reload
    /// the preview session if so. Acquires the session lock only long enough
    /// to clone the document, then releases before GPU work.
    fn sync_preview(&mut self) {
        let Some(session) = &self.session else { return };
        let Some(preview) = &mut self.preview else { return };

        let revision = session.revision();
        let generation = session.playback_generation();

        let needs_reload = self.last_revision.as_ref() != Some(&revision)
            || self.last_generation != generation;

        if needs_reload {
            let document = session.document();
            match preview.reload(document, generation) {
                Ok(()) => {
                    self.last_revision = Some(revision);
                    self.last_generation = generation;
                }
                Err(error) => {
                    eprintln!("preview reload failed: {error}");
                }
            }
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let attrs = Window::default_attributes()
                .with_title("The Arena — anim")
                .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 720.0));
            match event_loop.create_window(attrs) {
                Ok(w) => {
                    let window = Arc::new(w);
                    self.editor_ui = Some(EditorUi::new(&window));
                    if let (Some(pending), Some(session)) =
                        (self.pending_project.take(), &self.session)
                    {
                        let doc = session.document();
                        match preview::Preview::open_with_surface(
                            doc,
                            &pending.path,
                            pending.scene,
                            Arc::clone(&window),
                        ) {
                            Ok(preview) => {
                                self.preview = Some(preview);
                            }
                            Err(error) => {
                                eprintln!("could not open viewport preview: {error}");
                                event_loop.exit();
                                return;
                            }
                        }
                    }
                    window.request_redraw();
                    self.window = Some(window);
                }
                Err(e) => {
                    eprintln!("window creation failed, exiting orderly: {e}");
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let consumed =
            if let (Some(editor_ui), Some(window)) = (&mut self.editor_ui, &self.window) {
                let response = editor_ui.on_window_event(window, &event);
                if response.repaint || response.consumed {
                    window.request_redraw();
                }
                response.consumed
            } else {
                false
            };
        if consumed
            && !matches!(
                event,
                WindowEvent::RedrawRequested
                    | WindowEvent::Resized(_)
                    | WindowEvent::CloseRequested
                    | WindowEvent::ModifiersChanged { .. }
            )
        {
            return;
        }
        let action = match event {
            WindowEvent::CloseRequested => self.router.route(AppEvent::CloseRequested),
            WindowEvent::RedrawRequested => {
                self.sync_preview();

                let playing = self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.current().transport.playing);
                self.router.set_paused(!playing);

                if let Some(session) = &self.session {
                    let mut frame = session.current().transport.position_frame;
                    if playing {
                        frame += 1;
                        session.transport_seek(frame);
                    }
                    let ui_update = if let (
                        Some(session),
                        Some(window),
                        Some(editor_ui),
                        Some(preview),
                    ) =
                        (&self.session, &self.window, &mut self.editor_ui, &self.preview)
                    {
                        let document = session.document();
                        Some(editor_ui.update(window, &document, preview.scene_id(), frame))
                    } else {
                        None
                    };
                    let mut submitted = false;
                    if let Some(update) = &ui_update {
                        for action in &update.actions {
                            let UiAction::Submit { label, commands, clear_draft } = action;
                            match session.submit_commands(*label, commands.clone()) {
                                Ok(_) => {
                                    submitted = true;
                                    if *clear_draft {
                                        if let Some(editor_ui) = &mut self.editor_ui {
                                            editor_ui.clear_draft();
                                        }
                                    }
                                }
                                Err(error) => {
                                    if let Some(editor_ui) = &mut self.editor_ui {
                                        editor_ui.set_error(error.to_string());
                                    }
                                }
                            }
                        }
                    }
                    if submitted {
                        self.sync_preview();
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                    }
                    if let (Some(preview), Some(window)) = (&mut self.preview, &self.window)
                    {
                        let result = if let Some(update) = &ui_update {
                            preview.present_with_ui(frame, &update.render)
                        } else {
                            preview.present(frame)
                        };
                        match result {
                            Ok(
                                PresentOutcome::Presented | PresentOutcome::OffscreenOnly,
                            ) => {
                                let state_tag = if playing { "Playing" } else { "Paused" };
                                window.set_title(&format!(
                                    "The Arena — {state_tag} frame {frame} (scene {})",
                                    preview.scene_id()
                                ));
                            }
                            Ok(PresentOutcome::Reconfigured) => {
                                window.request_redraw();
                            }
                            Ok(PresentOutcome::Suspended | PresentOutcome::Timeout) => {}
                            Err(PresentError::OutOfMemory) => {
                                eprintln!("GPU surface out of memory, shutting down");
                                self.shutdown_orderly();
                                event_loop.exit();
                                return;
                            }
                            Err(PresentError::Other(error)) => {
                                eprintln!("preview frame {frame}: {error}");
                                window.set_title(&format!(
                                    "The Arena — Preview failed at frame {frame}"
                                ));
                            }
                        }
                    }
                    self.router.route(AppEvent::RedrawRequested)
                } else {
                    self.router.route(AppEvent::RedrawRequested)
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(preview) = &mut self.preview {
                    if let Err(error) = preview.resize(size.width, size.height) {
                        eprintln!("viewport resize failed: {error}");
                    }
                }
                self.router
                    .route(AppEvent::Resized { width: size.width, height: size.height })
            }
            WindowEvent::Focused(focused) => {
                self.router.route(AppEvent::Focused { focused })
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                Action::None
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    let ctrl = self.modifiers.control_key();
                    let shift = self.modifiers.shift_key();

                    // Undo: Ctrl+Z
                    if event.logical_key == Key::Character("z".into())
                        && ctrl
                        && !shift
                    {
                        if let Some(session) = &self.session {
                            if let Err(error) = session.undo() {
                                eprintln!("undo: {error}");
                            }
                        }
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                        return;
                    }

                    // Redo: Ctrl+Shift+Z or Ctrl+Y
                    if (event.logical_key == Key::Character("z".into())
                        && ctrl
                        && shift)
                        || (event.logical_key == Key::Character("y".into()) && ctrl)
                    {
                        if let Some(session) = &self.session {
                            if let Err(error) = session.redo() {
                                eprintln!("redo: {error}");
                            }
                        }
                        if let Some(window) = &self.window {
                            window.request_redraw();
                        }
                        return;
                    }

                    // Preview stepping (arrows), seek home (Home), and scene selector (PageUp/PageDown).
                    if let Some(preview) = &mut self.preview {
                        let scene_delta = match event.logical_key {
                            Key::Named(NamedKey::PageUp) => Some(-1),
                            Key::Named(NamedKey::PageDown) => Some(1),
                            _ => None,
                        };
                        if let Some(delta) = scene_delta {
                            if let Err(error) = preview.cycle_scene(delta) {
                                eprintln!("scene switch: {error}");
                            }
                            if let Some(window) = &self.window {
                                window.request_redraw();
                            }
                            return;
                        }

                        if event.logical_key == Key::Named(NamedKey::Home) {
                            if let Some(session) = &self.session {
                                session.transport_pause();
                                session.transport_seek(0);
                            }
                            if let Some(window) = &self.window {
                                window.request_redraw();
                            }
                            return;
                        }

                        let direction = match event.logical_key {
                            Key::Named(NamedKey::ArrowLeft) => Some(-1),
                            Key::Named(NamedKey::ArrowRight) => Some(1),
                            _ => None,
                        };
                        if let Some(direction) = direction {
                            if let Some(session) = &self.session {
                                if let Err(error) = session.transport_step(direction) {
                                    eprintln!("preview transport: {error}");
                                }
                            }
                            if let Some(window) = &self.window {
                                window.request_redraw();
                            }
                            return;
                        }
                    }

                    // Space toggles play/pause.
                    if let Some(key) = event.logical_key.to_text() {
                        if let Some(session) = &self.session {
                            if key == " " {
                                let snap = session.current();
                                if snap.transport.playing {
                                    session.transport_pause();
                                } else {
                                    session.transport_play();
                                    if let Some(window) = &self.window {
                                        window.request_redraw();
                                    }
                                }
                            }
                        }
                    }
                }
                Action::None
            }
            _ => Action::None,
        };

        match action {
            Action::RequestRedraw => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            Action::Shutdown => {
                self.shutdown_orderly();
                event_loop.exit();
            }
            Action::HandleDeviceLoss => {
                if let Some(session) = &self.session {
                    session.reset_quality_full();
                }
            }
            Action::None => {}
        }
    }
}

fn main() {
    for line in gpu_startup_reminder() {
        println!("{line}");
    }

    let event_loop = EventLoop::builder().build().expect("event loop");
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut args = std::env::args_os().skip(1);
    let mut project: Option<PathBuf> = None;
    let mut scene: Option<anim_core::SceneId> = None;
    while let Some(flag) = args.next() {
        if flag == "--project" {
            let Some(path) = args.next() else {
                eprintln!("Usage: anim_app [--project PATH [--scene SCENE_ID]]");
                std::process::exit(2);
            };
            project = Some(PathBuf::from(path));
        } else if flag == "--scene" {
            let Some(raw) = args.next() else {
                eprintln!("Usage: anim_app [--project PATH [--scene SCENE_ID]]");
                std::process::exit(2);
            };
            let s = raw.to_string_lossy();
            let parsed = s.parse::<anim_core::SceneId>().unwrap_or_else(|e| {
                eprintln!("invalid --scene ID '{s}': {e}");
                std::process::exit(2);
            });
            scene = Some(parsed);
        } else {
            eprintln!("Usage: anim_app [--project PATH [--scene SCENE_ID]]");
            std::process::exit(2);
        }
    }
    let mut app = App::new(project, scene).unwrap_or_else(|error| {
        eprintln!("could not open preview: {error}");
        std::process::exit(1);
    });

    if let Err(e) = event_loop.run_app(&mut app) {
        eprintln!("event loop error: {e}");
        std::process::exit(1);
    }
    // Orderly shutdown completed inside App (spec 19.5 step 10).
}
