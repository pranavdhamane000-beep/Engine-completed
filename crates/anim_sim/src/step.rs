//! Main simulation step and advance loop (spec §14.9, §14.10).
//!
//! `step_once` is THE canonical transition function — identical code path
//! for forward, warm-up, replay, and export. The ONLY differences are the
//! mode's checkpoint policy and the export frame-boundary capture guarantee.

use crate::clock::SimTick;
use crate::error::SimResult;
use crate::events::TickSchedule;
use crate::mode::SimulationMode;
use crate::particles::{integrate_particles, process_emitters};
use crate::springs::solve_springs;
use crate::state::{SimState, SimulationContext};

/// Execute ONE simulation tick: process emitters, integrate particles,
/// solve springs, advance the event cursor and the tick counter. Returns
/// the number of particles spawned this tick (diagnostics only).
/// NEVER captures checkpoints — the caller owns cache policy via mode.
pub fn step_once(
    state: &mut SimState,
    schedule: &TickSchedule,
    context: &mut SimulationContext,
) -> SimResult<u32> {
    let next = SimTick(state.tick.0.checked_add(1).ok_or_else(|| {
        crate::error::SimError::TickOverflow("step past maximum tick".into())
    })?);
    // Combat scenes publish the pose at the new state's exact tick. This
    // keeps export at a frame boundary aligned with the compiled action time.
    let solved_combat = context
        .compiled_combat
        .clone()
        .map(|combat| {
            crate::stages::combat::sample(
                &combat,
                context,
                next,
                state.clock,
                state.combat.as_ref(),
            )
        })
        .transpose()?;
    // 1. Consume scheduled events up to and including this tick.
    //    The cursor points at the NEXT unconsumed event; all schedule
    //    entries with tick == state.tick fire here, in CANONICAL order.
    while state.event_cursor < schedule.events.len() as u64 {
        let ev = &schedule.events[state.event_cursor as usize];
        if ev.tick.0 > state.tick.0 {
            break;
        }
        // (ev.tick < state.tick cannot happen: the cursor never rewinds
        // inside a live run; a restored checkpoint carries its own cursor.)
        state.event_cursor += 1;
    }

    // 2. Emitters (exact rational emission accumulator → spawns)
    let spawned = process_emitters(state, context)?;

    // 3. Particles: semi-implicit Euler
    integrate_particles(state)?;

    // 4. Springs: fixed Gauss-Seidel iterations
    solve_springs(state)?;

    // 4.5 Character solve (task 07). At each tick compute the exact frame
    // position from the clock and solve every compiled rig. The result is a
    // thin PartialEq packet stored on the state and included in checkpoints.
    let has_combat = solved_combat.is_some();
    if let Some((frames, pose)) = solved_combat {
        state.character = (!frames.is_empty()).then_some(frames);
        state.combat = Some(pose);
    } else if !context.compiled_characters.is_empty() {
        let fp = state
            .clock
            .frame_rate
            .frame_containing(state.clock.time_of_tick(next)?)
            .map_err(|e| crate::error::SimError::TickOverflow(e.to_string()))?;

        // Evaluate the scene snapshot at this frame for authored pose seeding.
        let snapshot = context
            .frame_cache
            .get_or_evaluate(&context.document, context.scene, fp)
            .map_err(|e| crate::error::SimError::MissingInput(format!("snapshot: {e}")))?;

        let mut frames = Vec::with_capacity(context.compiled_characters.len());
        for c in &context.compiled_characters {
            let frame =
                crate::stages::character::solve_frame(c, fp, &snapshot).map_err(|e| {
                    crate::error::SimError::MissingInput(format!("character solve: {e}"))
                })?;
            frames.push(frame);
        }
        state.character = Some(frames);
    }

    // 5. Advance the absolute tick
    state.tick = next;

    let contact_spawned = if has_combat {
        crate::particles::spawn_contact_effects(state, schedule, context)?
    } else {
        0
    };
    spawned.checked_add(contact_spawned).ok_or_else(|| {
        crate::error::SimError::TickOverflow("total spawn count overflow".into())
    })
}

/// A caller-owned observer run once per fixed tick, with the state AT that
/// tick (before the next step).
///
/// Task 24's shared playback uses this to advance camera movement controllers
/// and the face performance on the same canonical tick stream the simulation
/// uses, instead of re-deriving "which ticks did the warm-up skip" outside the
/// step loop. The observer may stamp derived data (the solved face stream) onto
/// the state; warm-up mode captures no checkpoints, so that never enters the
/// cache.
pub trait TickObserver {
    fn on_tick(&mut self, tick: SimTick, state: &mut SimState) -> SimResult<()>;
}

/// Advance `ticks` steps (or stop at `target_tick` if given). Checkpoint
/// capture follows the mode; capture-at-frame-boundary is exact for Export.
/// Returns the final tick reached.
pub fn advance(
    state: &mut SimState,
    schedule: &TickSchedule,
    context: &mut SimulationContext,
    ticks: u64,
    target_tick: Option<SimTick>,
    mode: SimulationMode,
) -> SimResult<SimTick> {
    advance_observed(state, schedule, context, ticks, target_tick, mode, None)
}

/// `advance` with a per-tick observer. `observer` sees tick 0 and every tick
/// reached by a successful step, in ascending order, with no duplicates.
pub fn advance_observed(
    state: &mut SimState,
    schedule: &TickSchedule,
    context: &mut SimulationContext,
    ticks: u64,
    target_tick: Option<SimTick>,
    mode: SimulationMode,
    mut observer: Option<&mut dyn TickObserver>,
) -> SimResult<SimTick> {
    let ticks_per_frame = state.clock.ticks_per_frame as i64;
    if let Some(observer) = observer.as_deref_mut() {
        observer.on_tick(state.tick, state)?;
    }
    for _ in 0..ticks {
        if let Some(target) = target_tick {
            if state.tick.0 >= target.0 {
                break;
            }
        }

        let at_frame_boundary = state.tick.0 % ticks_per_frame == 0;

        // Clone the (small) schedule so the step call doesn't hold an
        // immutable borrow of `context` alongside its mutable pass.
        let schedule = schedule.clone();
        step_once(state, &schedule, context)?;

        if let Some(observer) = observer.as_deref_mut() {
            observer.on_tick(state.tick, state)?;
        }

        if mode.captures_checkpoints() {
            let should_capture = if mode.forces_frame_capture() {
                at_frame_boundary
            } else {
                context.checkpoint_cache.should_capture(state.tick)
            };
            if should_capture {
                let chk = crate::checkpoint::capture_checkpoint(state)?;
                context.checkpoint_cache.insert(state.tick, chk);
            }
        }
    }
    Ok(state.tick)
}

/// Prepare a warm-started export run: warm-up (no checkpointing) from
/// initial state to target, then return the state for the export loop.
pub fn prepare_export(
    initial_state: &SimState,
    schedule: &TickSchedule,
    context: &mut SimulationContext,
    target_tick: Option<SimTick>,
) -> SimResult<SimState> {
    prepare_export_observed(initial_state, schedule, context, target_tick, None)
}

/// `prepare_export` with the Task 24 per-tick observer. This remains THE
/// warm-up entry point: a range export reaches its first frame through this
/// function, so an observer sees every skipped tick including frame 0.
pub fn prepare_export_observed(
    initial_state: &SimState,
    schedule: &TickSchedule,
    context: &mut SimulationContext,
    target_tick: Option<SimTick>,
    observer: Option<&mut dyn TickObserver>,
) -> SimResult<SimState> {
    let mut state = initial_state.clone();
    if let Some(target) = target_tick {
        if target.0 > 0 {
            advance_observed(
                &mut state,
                schedule,
                context,
                target.0 as u64,
                Some(target),
                SimulationMode::WarmUp,
                observer,
            )?;
        } else if let Some(observer) = observer {
            // Frame 0 is a real state the observer must see; no step runs, so
            // the loop above would never visit it.
            observer.on_tick(state.tick, &mut state)?;
        }
    } else if let Some(observer) = observer {
        observer.on_tick(state.tick, &mut state)?;
    }
    Ok(state)
}
