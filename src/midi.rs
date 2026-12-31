use std::sync::{Arc, Condvar};
use std::time::{Duration, Instant};

use midir::MidiOutputConnection;

use crate::arp::{ArpConfig, ArpRuntime, HeldArpNote};
use crate::sweetener::{EDO, SweetenerConfig, SweetenerTables};

pub const NUM_INPUTS: usize = 3;
const WHEEL_RANGE_SEMITONES: f32 = 1.0;

#[derive(Debug, Clone, Copy)]
pub struct ActiveVoice {
    pub chan: u8,
    pub sent_note: u8,
    pub base_semitone_diff: f32,
    pub edostep: Option<i16>,
}

pub struct MidiState {
    pub out_conn: Option<MidiOutputConnection>,
    pub note_to_channel: [[Option<ActiveVoice>; 128]; NUM_INPUTS],
    pub channel_busy: Vec<bool>,
    pub channel_enabled: [bool; 16], // Tracks user-toggled active channels
    pub last_allocated: u8,

    pub tuning: [f32; 128],
    pub extra_tunings: [[f32; 128]; NUM_INPUTS - 1],
    pub pitch_bend_range: u8,
    pub synth_pitch_center: f32,
    pub synth_ref_note: u8,
    pub input_pitch_bend: u16,
    pub is_mpe: bool,

    // Adaptive 41-EDO sweetener state
    pub sweetener_enabled: bool,
    pub sweetener_latched: bool,
    pub latched_classes: Vec<u8>,
    pub sweetener_config: SweetenerConfig,
    pub sweetener_tables: SweetenerTables,
    pub note_to_edostep: [Option<i16>; 128],
    pub extra_note_to_edostep: [[Option<i16>; 128]; NUM_INPUTS - 1],
    pub class_note_ons: [u8; EDO],
    pub current_class_cents: [f32; EDO],
    pub last_note_on_time: Option<Instant>,
    pub last_note_on_edostep: Option<i16>,
    pub last_sweeten_summary: String,

    // Arpeggiator state
    pub arp_config: ArpConfig,
    pub arp_runtime: ArpRuntime,
    pub arp_sounding_voices: Vec<ActiveVoice>,
    pub arp_notify: Option<Arc<Condvar>>,

    // Sustain-pedal Latch state
    pub latch_enabled: bool,
    pub physically_held: [[bool; 128]; NUM_INPUTS],

    // UI flash trackers
    pub input_flash: u8,
    pub output_flash: [u8; 16],

    #[cfg(test)]
    pub test_out_log: Vec<Vec<u8>>,
}

impl Default for MidiState {
    fn default() -> Self {
        let sweetener_config = SweetenerConfig::default();
        let sweetener_tables = SweetenerTables::new(sweetener_config.odd_limit);
        Self {
            out_conn: None,
            note_to_channel: [[None; 128]; NUM_INPUTS],
            channel_busy: vec![false; 16],
            channel_enabled: [true; 16],
            last_allocated: 0,
            tuning: [0.0; 128],
            extra_tunings: [[0.0; 128]; NUM_INPUTS - 1],
            pitch_bend_range: 12,
            synth_pitch_center: 440.0,
            synth_ref_note: 69,
            input_pitch_bend: 8192,
            is_mpe: false,
            sweetener_enabled: false,
            sweetener_latched: false,
            latched_classes: Vec::new(),
            sweetener_config,
            sweetener_tables,
            note_to_edostep: [None; 128],
            extra_note_to_edostep: [[None; 128]; NUM_INPUTS - 1],
            class_note_ons: [0; EDO],
            current_class_cents: [0.0; EDO],
            last_note_on_time: None,
            last_note_on_edostep: None,
            last_sweeten_summary: "Inactive".to_string(),
            arp_config: ArpConfig::default(),
            arp_runtime: ArpRuntime::default(),
            arp_sounding_voices: Vec::new(),
            arp_notify: None,
            latch_enabled: false,
            physically_held: [[false; 128]; NUM_INPUTS],
            input_flash: 0,
            output_flash: [0; 16],
            #[cfg(test)]
            test_out_log: Vec::new(),
        }
    }
}

impl MidiState {
    fn tuning_for_input(&self, input_idx: usize, note: usize) -> f32 {
        if input_idx == 0 {
            self.tuning[note]
        } else {
            self.extra_tunings[input_idx - 1][note]
        }
    }

    fn edostep_for_input(&self, input_idx: usize, note: usize) -> Option<i16> {
        if input_idx == 0 {
            self.note_to_edostep[note]
        } else {
            self.extra_note_to_edostep[input_idx - 1][note]
        }
    }

    pub fn any_physically_held(&self) -> bool {
        self.physically_held
            .iter()
            .any(|notes| notes.iter().any(|&held| held))
    }

    /// Count of notes currently held alive only because of Latch (physically released).
    pub fn latched_sustained_count(&self) -> usize {
        if !self.latch_enabled {
            return 0;
        }
        if self.arp_config.enabled {
            self.arp_runtime
                .held_notes
                .iter()
                .filter(|n| !self.physically_held[n.input_idx][n.input_note as usize])
                .count()
        } else {
            let mut count = 0usize;
            for (input_idx, voices) in self.note_to_channel.iter().enumerate() {
                for (note, slot) in voices.iter().enumerate() {
                    if slot.is_some() && !self.physically_held[input_idx][note] {
                        count += 1;
                    }
                }
            }
            count
        }
    }
}

pub fn send_mpe_configuration(out_conn: &mut MidiOutputConnection, member_channels: u8) {
    let messages = [
        [0xB0, 101, 0],
        [0xB0, 100, 6],
        [0xB0, 6, member_channels],
        [0xB0, 38, 0],
    ];
    for msg in messages.iter() {
        let _ = out_conn.send(msg);
    }
}

fn send_midi(state: &mut MidiState, msg: &[u8]) {
    #[cfg(test)]
    state.test_out_log.push(msg.to_vec());

    if let Some(conn) = &mut state.out_conn {
        let _ = conn.send(msg);
    }
}

fn calculate_pitch_bend(semitone_diff: f32, pb_range: u8) -> u16 {
    let range = pb_range.max(1) as f32;
    (8192.0 + (semitone_diff / range) * 8192.0)
        .round()
        .clamp(0.0, 16383.0) as u16
}

fn wheel_semitone_shift(input_pitch_bend: u16) -> f32 {
    ((input_pitch_bend as f32 - 8192.0) / 8192.0) * WHEEL_RANGE_SEMITONES
}

fn compute_voice_pitch_bend(voice: &ActiveVoice, state: &MidiState) -> u16 {
    let sweet_semitones = if state.sweetener_enabled {
        match voice.edostep {
            Some(step) => {
                let class = step.rem_euclid(EDO as i16) as usize;
                state.current_class_cents[class] / 100.0
            }
            None => 0.0,
        }
    } else {
        0.0
    };
    let wheel_shift = if state.is_mpe {
        0.0
    } else {
        wheel_semitone_shift(state.input_pitch_bend)
    };
    calculate_pitch_bend(
        voice.base_semitone_diff + sweet_semitones + wheel_shift,
        state.pitch_bend_range,
    )
}

/// Recompute per-class sweetening offsets from the currently active 41-EDO pitch classes
/// (or from `latched_classes` while tuning latch is engaged).
pub fn recompute_sweetening(state: &mut MidiState) {
    if state.sweetener_latched {
        if state.latched_classes.is_empty() {
            state.current_class_cents = [0.0; EDO];
            state.last_sweeten_summary = "LATCHED (41-EDO)".to_string();
            return;
        }
        let res = state
            .sweetener_tables
            .solve(&state.latched_classes, &state.sweetener_config);
        state.current_class_cents = res.class_cents;
        state.last_sweeten_summary = format!("LATCHED: {}", res.summary);
        return;
    }

    let mut active_classes = Vec::new();
    for (class, &count) in state.class_note_ons.iter().enumerate() {
        if count > 0 {
            active_classes.push(class as u8);
        }
    }
    if active_classes.is_empty() {
        state.current_class_cents = [0.0; EDO];
        state.last_sweeten_summary = "Ready (41-EDO)".to_string();
        return;
    }
    let res = state
        .sweetener_tables
        .solve(&active_classes, &state.sweetener_config);
    state.current_class_cents = res.class_cents;
    state.last_sweeten_summary = res.summary;
}

/// Toggle tuning latch for Sweetkeys (41-EDO).
/// Latching freezes sweetening to the chord currently being held; unlatching resumes adaptive mode.
pub fn toggle_sweetener_latch(state: &mut MidiState) -> Result<String, String> {
    if !state.sweetener_enabled {
        return Err("Sweetkeys (41 EDO) is not active.".into());
    }
    if state.sweetener_latched {
        state.sweetener_latched = false;
        state.latched_classes.clear();
        recompute_sweetening(state);
        rebend_active_voices(state);
        Ok("Sweetkeys tuning unlatched (normal adaptive mode).".to_string())
    } else {
        let active: Vec<u8> = state
            .class_note_ons
            .iter()
            .enumerate()
            .filter_map(|(c, &count)| (count > 0).then_some(c as u8))
            .collect();
        if active.is_empty() {
            return Err("Hold a chord before pressing 'l' to latch tuning.".into());
        }
        state.latched_classes = active;
        state.sweetener_latched = true;
        recompute_sweetening(state);
        rebend_active_voices(state);
        Ok(format!(
            "Sweetkeys tuning latched ({}).",
            state.last_sweeten_summary
        ))
    }
}

/// Broadcast updated pitch-bend messages to all currently sounding voices across all inputs and arp.
pub fn rebend_active_voices(state: &mut MidiState) {
    let mut bends = Vec::with_capacity(state.arp_sounding_voices.len() + 16);
    for voices in &state.note_to_channel {
        for voice in voices.iter().flatten() {
            let pb = compute_voice_pitch_bend(voice, state);
            bends.push((voice.chan, pb));
        }
    }
    for voice in &state.arp_sounding_voices {
        let pb = compute_voice_pitch_bend(voice, state);
        bends.push((voice.chan, pb));
    }
    for (chan, pb_val) in bends {
        send_midi(
            state,
            &[0xE0 | chan, (pb_val & 0x7F) as u8, (pb_val >> 7) as u8],
        );
    }
}

fn notify_arp(state: &MidiState) {
    if let Some(cv) = &state.arp_notify {
        cv.notify_one();
    }
}

fn release_arp_sounding_voices(state: &mut MidiState) {
    let sounding = std::mem::take(&mut state.arp_sounding_voices);
    for voice in sounding {
        state.channel_busy[voice.chan as usize] = false;
        send_midi(state, &[0x80 | voice.chan, voice.sent_note, 0]);
    }
}

fn release_all_direct_voices(state: &mut MidiState) {
    let mut released = Vec::new();
    for voices in &mut state.note_to_channel {
        for slot in voices.iter_mut() {
            if let Some(voice) = slot.take() {
                state.channel_busy[voice.chan as usize] = false;
                released.push((voice.chan, voice.sent_note));
            }
        }
    }
    for (chan, sent_note) in released {
        send_midi(state, &[0x80 | chan, sent_note, 0]);
    }
}

fn release_all_latched_for_new_chord(state: &mut MidiState) {
    if state.arp_config.enabled {
        release_arp_sounding_voices(state);
        state.arp_runtime.clear_all();
    } else {
        release_all_direct_voices(state);
    }
    if state.sweetener_enabled {
        state.class_note_ons = [0; EDO];
        state.last_note_on_time = None;
        state.last_note_on_edostep = None;
        if !state.sweetener_latched {
            state.current_class_cents = [0.0; EDO];
            state.last_sweeten_summary = "Ready (41-EDO)".to_string();
        }
    }
}

/// Enable or disable the global sustain-pedal Latch mode.
/// Turning Latch OFF ends all notes that have already been physically released.
pub fn set_latch_enabled(state: &mut MidiState, enabled: bool) {
    if state.latch_enabled == enabled {
        return;
    }
    state.latch_enabled = enabled;
    if enabled {
        return;
    }

    let mut released_any = false;
    if state.arp_config.enabled {
        let mut kept = Vec::with_capacity(state.arp_runtime.held_notes.len());
        for note in state.arp_runtime.held_notes.drain(..) {
            if state.physically_held[note.input_idx][note.input_note as usize] {
                kept.push(note);
            } else {
                released_any = true;
                if state.sweetener_enabled
                    && let Some(step) = note.edostep
                {
                    let class = step.rem_euclid(EDO as i16) as usize;
                    state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
                }
            }
        }
        state.arp_runtime.held_notes = kept;
        if released_any {
            state.arp_runtime.mark_chord_changed();
            if state.arp_runtime.held_notes.is_empty() {
                release_arp_sounding_voices(state);
                state.arp_runtime.clear_all();
            }
            notify_arp(state);
        }
    } else {
        let mut released = Vec::new();
        for (input_idx, voices) in state.note_to_channel.iter_mut().enumerate() {
            for (note, slot) in voices.iter_mut().enumerate() {
                if !state.physically_held[input_idx][note]
                    && let Some(voice) = slot.take()
                {
                    released_any = true;
                    state.channel_busy[voice.chan as usize] = false;
                    if state.sweetener_enabled
                        && let Some(step) = voice.edostep
                    {
                        let class = step.rem_euclid(EDO as i16) as usize;
                        state.class_note_ons[class] =
                            state.class_note_ons[class].saturating_sub(1);
                    }
                    released.push((voice.chan, voice.sent_note));
                }
            }
        }
        for (chan, sent_note) in released {
            send_midi(state, &[0x80 | chan, sent_note, 0]);
        }
    }

    if released_any && state.sweetener_enabled && !state.sweetener_latched {
        recompute_sweetening(state);
        rebend_active_voices(state);
    }
}

/// Update arpeggiator configuration cleanly, handling enable/disable transitions and live rate changes.
pub fn set_arp_config(state: &mut MidiState, new_config: ArpConfig) {
    let enabled_changed = state.arp_config.enabled != new_config.enabled;
    let mode_changed = state.arp_config.mode != new_config.mode;
    let rate_changed = state.arp_config.timing_mode != new_config.timing_mode
        || (state.arp_config.bpm - new_config.bpm).abs() > f32::EPSILON
        || state.arp_config.division != new_config.division
        || state.arp_config.triplet != new_config.triplet
        || state.arp_config.dotted != new_config.dotted
        || (state.arp_config.rate_ms - new_config.rate_ms).abs() > f32::EPSILON;

    if enabled_changed {
        if new_config.enabled {
            release_all_direct_voices(state);
        } else {
            release_arp_sounding_voices(state);
        }
        state.arp_runtime.clear_all();
        if state.sweetener_enabled {
            state.class_note_ons = [0; EDO];
            state.last_note_on_time = None;
            state.last_note_on_edostep = None;
            recompute_sweetening(state);
        }
    } else if mode_changed {
        state.arp_runtime.reset_pattern();
    }

    state.arp_config = new_config;

    if state.arp_config.enabled
        && rate_changed
        && let Some(next_at) = state.arp_runtime.next_step_at
    {
        let max_next = Instant::now() + state.arp_config.step_duration();
        if next_at > max_next {
            state.arp_runtime.next_step_at = Some(max_next);
        }
    }

    notify_arp(state);
}

/// Re-synchronize Sweetkeys `class_note_ons` against currently held arp notes after a tuning remap.
pub fn resync_arp_held_sweetener(state: &mut MidiState) {
    if !state.arp_config.enabled || !state.sweetener_enabled {
        return;
    }
    state.class_note_ons = [0; EDO];
    for idx in 0..state.arp_runtime.held_notes.len() {
        let input_idx = state.arp_runtime.held_notes[idx].input_idx;
        let input_note = state.arp_runtime.held_notes[idx].input_note as usize;
        let edostep = state.edostep_for_input(input_idx, input_note);
        state.arp_runtime.held_notes[idx].edostep = edostep;
        if let Some(step) = edostep {
            let class = step.rem_euclid(EDO as i16) as usize;
            state.class_note_ons[class] = state.class_note_ons[class].saturating_add(1);
        }
    }
    recompute_sweetening(state);
    rebend_active_voices(state);
}

fn trigger_output_voice(
    state: &mut MidiState,
    target_hz: f32,
    velocity: u8,
    edostep: Option<i16>,
    is_mpe: bool,
) -> Option<ActiveVoice> {
    if target_hz <= 0.0 || !target_hz.is_finite() {
        return None;
    }
    let chan = allocate_channel(state, is_mpe)?;

    let exact_note =
        state.synth_ref_note as f32 + 12.0 * (target_hz / state.synth_pitch_center).log2();
    let nearest_note = exact_note.round().clamp(0.0, 127.0) as u8;
    let base_semitone_diff = exact_note - nearest_note as f32;

    let voice = ActiveVoice {
        chan,
        sent_note: nearest_note,
        base_semitone_diff,
        edostep,
    };
    let pb_val = compute_voice_pitch_bend(&voice, state);

    state.channel_busy[chan as usize] = true;
    state.last_allocated = chan;
    state.output_flash[chan as usize] = 5;

    let note_msg = [0x90 | chan, nearest_note, velocity];
    let pb_msg = [0xE0 | chan, (pb_val & 0x7F) as u8, (pb_val >> 7) as u8];
    if is_mpe {
        send_midi(state, &note_msg);
        send_midi(state, &pb_msg);
    } else {
        send_midi(state, &pb_msg);
        send_midi(state, &note_msg);
    }
    Some(voice)
}

/// Advance the arpeggiator clock if due. Returns the duration until the next scheduled step, if any.
pub fn arp_tick(state: &mut MidiState, now: Instant) -> Option<Duration> {
    if !state.arp_config.enabled || state.arp_runtime.held_notes.is_empty() {
        if !state.arp_sounding_voices.is_empty() {
            release_arp_sounding_voices(state);
        }
        state.arp_runtime.next_step_at = None;
        return None;
    }

    let step_dur = state.arp_config.step_duration();
    let next_scheduled = match state.arp_runtime.next_step_at {
        Some(next_at) if now < next_at => return Some(next_at - now),
        Some(next_at) => {
            let candidate = next_at + step_dur;
            if candidate <= now {
                now + step_dur
            } else {
                candidate
            }
        }
        None => now + step_dur,
    };

    release_arp_sounding_voices(state);

    let triggers = {
        let tuning = &state.tuning;
        let extra_tunings = &state.extra_tunings;
        state
            .arp_runtime
            .next_triggers(&state.arp_config, |idx, note| {
                if idx == 0 {
                    tuning[note as usize]
                } else {
                    extra_tunings[idx - 1][note as usize]
                }
            })
    };

    let is_mpe = state.is_mpe;
    for trigger in triggers {
        let base_hz = state.tuning_for_input(trigger.input_idx, trigger.input_note as usize);
        if base_hz <= 0.0 {
            continue;
        }
        let shifted_hz = base_hz * 2.0_f32.powi(trigger.octave_shift as i32);
        let edostep = if state.sweetener_enabled {
            state
                .edostep_for_input(trigger.input_idx, trigger.input_note as usize)
                .map(|s| s.saturating_add(trigger.octave_shift as i16 * EDO as i16))
        } else {
            None
        };
        if let Some(voice) =
            trigger_output_voice(state, shifted_hz, trigger.velocity, edostep, is_mpe)
        {
            state.arp_sounding_voices.push(voice);
        }
    }

    state.arp_runtime.next_step_at = Some(next_scheduled);
    Some(next_scheduled.saturating_duration_since(now))
}

/// Release any sounding voices originating from a specific input slot (e.g., on device disconnect/change).
pub fn release_input_voices(input_idx: usize, state: &mut MidiState) {
    if input_idx >= NUM_INPUTS {
        return;
    }

    state.physically_held[input_idx] = [false; 128];

    let mut removed_any_arp = false;
    if state.arp_config.enabled {
        let mut kept = Vec::with_capacity(state.arp_runtime.held_notes.len());
        for note in state.arp_runtime.held_notes.drain(..) {
            if note.input_idx == input_idx {
                removed_any_arp = true;
                if state.sweetener_enabled
                    && let Some(step) = note.edostep
                {
                    let class = step.rem_euclid(EDO as i16) as usize;
                    state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
                }
            } else {
                kept.push(note);
            }
        }
        state.arp_runtime.held_notes = kept;
        if removed_any_arp {
            state.arp_runtime.mark_chord_changed();
            if state.arp_runtime.held_notes.is_empty() {
                release_arp_sounding_voices(state);
                state.arp_runtime.clear_all();
            }
        }
    }

    let mut released = [(0u8, 0u8); 128];
    let mut count = 0usize;
    for slot in &mut state.note_to_channel[input_idx] {
        if let Some(voice) = slot.take() {
            state.channel_busy[voice.chan as usize] = false;
            if state.sweetener_enabled
                && let Some(step) = voice.edostep
            {
                let class = step.rem_euclid(EDO as i16) as usize;
                state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
            }
            released[count] = (voice.chan, voice.sent_note);
            count += 1;
        }
    }
    for &(chan, sent_note) in &released[..count] {
        send_midi(state, &[0x80 | chan, sent_note, 0]);
    }
    if (count > 0 || removed_any_arp) && state.sweetener_enabled && !state.sweetener_latched {
        recompute_sweetening(state);
        rebend_active_voices(state);
    }
    if removed_any_arp {
        notify_arp(state);
    }
}

fn allocate_channel(state: &MidiState, is_mpe: bool) -> Option<u8> {
    if is_mpe {
        let last_offset = if state.last_allocated > 0 {
            state.last_allocated - 1
        } else {
            0
        };
        for i in 0..15u8 {
            let idx = (last_offset + i + 1) % 15;
            let chan = 1 + idx; // Maps 0-14 to Channels 2-16
            if !state.channel_busy[chan as usize] && state.channel_enabled[chan as usize] {
                return Some(chan);
            }
        }
    } else {
        for i in 0..16u8 {
            let chan = (state.last_allocated + i + 1) % 16;
            if !state.channel_busy[chan as usize] && state.channel_enabled[chan as usize] {
                return Some(chan);
            }
        }
    }
    None
}

fn handle_note_on(input_idx: usize, message: &[u8], state: &mut MidiState, is_mpe: bool) {
    let input_note = (message[1] & 0x7F) as usize;

    // In Latch mode, once every key has been released, the next Note On ends all prior latched notes.
    // (Skip clearing if the target note has zero frequency so invalid notes don't cut the held chord.)
    let target_hz = state.tuning_for_input(input_idx, input_note);
    if target_hz > 0.0 && state.latch_enabled && !state.any_physically_held() {
        release_all_latched_for_new_chord(state);
    }
    state.physically_held[input_idx][input_note] = true;

    if state.arp_config.enabled {
        if target_hz <= 0.0 {
            return;
        }

        if let Some(pos) = state
            .arp_runtime
            .held_notes
            .iter()
            .position(|n| n.input_idx == input_idx && n.input_note as usize == input_note)
        {
            let old = state.arp_runtime.held_notes.remove(pos);
            if state.sweetener_enabled
                && let Some(step) = old.edostep
            {
                let class = step.rem_euclid(EDO as i16) as usize;
                state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
            }
        }

        let edostep = if state.sweetener_enabled {
            state.edostep_for_input(input_idx, input_note)
        } else {
            None
        };
        let was_empty = state.arp_runtime.held_notes.is_empty();
        let press_seq = state.arp_runtime.next_press_seq;
        state.arp_runtime.next_press_seq = press_seq.wrapping_add(1);
        state.arp_runtime.held_notes.push(HeldArpNote {
            input_idx,
            input_note: input_note as u8,
            velocity: message[2],
            press_seq,
            edostep,
        });
        state.arp_runtime.mark_chord_changed();

        if state.sweetener_enabled
            && let Some(step) = edostep
        {
            let class = step.rem_euclid(EDO as i16) as usize;
            state.class_note_ons[class] = state.class_note_ons[class].saturating_add(1);
            state.last_note_on_time = Some(Instant::now());
            state.last_note_on_edostep = Some(step);
            if !state.sweetener_latched {
                recompute_sweetening(state);
                rebend_active_voices(state);
            }
        }

        if was_empty {
            let now = Instant::now();
            state.arp_runtime.next_step_at = Some(now);
            arp_tick(state, now);
            notify_arp(state);
        }
        return;
    }

    // Release any stale voice already mapped to this (input_idx, input_note) to prevent channel/class leaks
    if let Some(old_voice) = state.note_to_channel[input_idx][input_note].take() {
        state.channel_busy[old_voice.chan as usize] = false;
        if state.sweetener_enabled
            && let Some(step) = old_voice.edostep
        {
            let class = step.rem_euclid(EDO as i16) as usize;
            state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
        }
        send_midi(state, &[0x80 | old_voice.chan, old_voice.sent_note, 0]);
    }

    let target_hz = state.tuning_for_input(input_idx, input_note);
    if target_hz <= 0.0 {
        return;
    }

    let edostep = if state.sweetener_enabled {
        state.edostep_for_input(input_idx, input_note)
    } else {
        None
    };

    if state.sweetener_enabled
        && let Some(step) = edostep
    {
        let class = step.rem_euclid(EDO as i16) as usize;
        state.class_note_ons[class] = state.class_note_ons[class].saturating_add(1);
        state.last_note_on_time = Some(Instant::now());
        state.last_note_on_edostep = Some(step);
        if !state.sweetener_latched {
            recompute_sweetening(state);
            rebend_active_voices(state);
        }
    }

    if let Some(voice) = trigger_output_voice(state, target_hz, message[2], edostep, is_mpe) {
        state.note_to_channel[input_idx][input_note] = Some(voice);
    }
}

fn handle_note_off(input_idx: usize, message: &[u8], state: &mut MidiState) {
    let msg_type = message[0] & 0xF0;
    let input_note = (message[1] & 0x7F) as usize;

    state.physically_held[input_idx][input_note] = false;
    if state.latch_enabled {
        return;
    }

    if state.arp_config.enabled {
        let Some(pos) = state
            .arp_runtime
            .held_notes
            .iter()
            .position(|n| n.input_idx == input_idx && n.input_note as usize == input_note)
        else {
            return;
        };
        let removed = state.arp_runtime.held_notes.remove(pos);
        state.arp_runtime.mark_chord_changed();

        if state.sweetener_enabled
            && let Some(step) = removed.edostep
        {
            let class = step.rem_euclid(EDO as i16) as usize;
            state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
        }

        if state.arp_runtime.held_notes.is_empty() {
            release_arp_sounding_voices(state);
            state.arp_runtime.clear_all();
            if state.sweetener_enabled && !state.sweetener_latched {
                state.current_class_cents = [0.0; EDO];
                state.last_sweeten_summary = "Ready (41-EDO)".to_string();
            }
        } else if state.sweetener_enabled
            && !state.sweetener_latched
            && let Some(step) = removed.edostep
            && let Some(last_on) = state.last_note_on_time
            && last_on.elapsed() <= Duration::from_millis(state.sweetener_config.lookback_ms)
            && state.last_note_on_edostep != Some(step)
        {
            recompute_sweetening(state);
            rebend_active_voices(state);
        }
        return;
    }

    let Some(voice) = state.note_to_channel[input_idx][input_note].take() else {
        return;
    };
    state.channel_busy[voice.chan as usize] = false;
    send_midi(state, &[msg_type | voice.chan, voice.sent_note, message[2]]);

    if state.sweetener_enabled
        && let Some(step) = voice.edostep
    {
        let class = step.rem_euclid(EDO as i16) as usize;
        state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
        if !state.sweetener_latched {
            if state.class_note_ons.iter().all(|&c| c == 0) {
                state.current_class_cents = [0.0; EDO];
                state.last_sweeten_summary = "Ready (41-EDO)".to_string();
            } else if let Some(last_on) = state.last_note_on_time
                && last_on.elapsed() <= Duration::from_millis(state.sweetener_config.lookback_ms)
                && state.last_note_on_edostep != Some(step)
            {
                recompute_sweetening(state);
                rebend_active_voices(state);
            }
        }
    }
}

#[allow(dead_code)]
pub fn process_midi(message: &[u8], state: &mut MidiState) {
    process_midi_from_input(0, message, state);
}

pub fn process_midi_from_input(input_idx: usize, message: &[u8], state: &mut MidiState) {
    if message.is_empty() || input_idx >= NUM_INPUTS {
        return;
    }
    if input_idx > 0 && !state.sweetener_enabled {
        return;
    }

    // Trigger UI flash for incoming MIDI
    state.input_flash = 5;

    if state.is_mpe {
        process_mpe_mode(input_idx, message, state);
    } else {
        process_multitimbral_mode(input_idx, message, state);
    }
}

fn process_mpe_mode(input_idx: usize, message: &[u8], state: &mut MidiState) {
    let status = message[0];
    let msg_type = status & 0xF0;

    if message.len() >= 3 && (msg_type == 0x90 || msg_type == 0x80) {
        let is_note_on = msg_type == 0x90 && message[2] > 0;
        if is_note_on {
            handle_note_on(input_idx, message, state, true);
        } else {
            handle_note_off(input_idx, message, state);
        }
    } else if status >= 0xF0 {
        send_midi(state, message);
    } else {
        let mut out_msg = message.to_vec();
        out_msg[0] = msg_type;
        state.output_flash[0] = 5; // Global messages flash Channel 1 dot
        send_midi(state, &out_msg);
    }
}

fn process_multitimbral_mode(input_idx: usize, message: &[u8], state: &mut MidiState) {
    let status = message[0];
    let msg_type = status & 0xF0;

    if message.len() >= 3 && (msg_type == 0x90 || msg_type == 0x80) {
        let is_note_on = msg_type == 0x90 && message[2] > 0;
        if is_note_on {
            handle_note_on(input_idx, message, state, false);
        } else {
            handle_note_off(input_idx, message, state);
        }
    } else if msg_type == 0xE0 && message.len() >= 3 {
        let pb_in = (message[1] as u16) | ((message[2] as u16) << 7);
        state.input_pitch_bend = pb_in;
        rebend_active_voices(state);
    } else if status >= 0xF0 {
        send_midi(state, message);
    } else {
        let mut out_msg = message.to_vec();
        for chan in 0..16 {
            if state.channel_enabled[chan] {
                out_msg[0] = msg_type | chan as u8;
                state.output_flash[chan] = 5;
                send_midi(state, &out_msg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sweetener::CenteringMethod;

    fn setup_41edo_state(is_mpe: bool) -> MidiState {
        let mut state = MidiState {
            is_mpe,
            pitch_bend_range: if is_mpe { 48 } else { 12 },
            sweetener_enabled: true,
            sweetener_config: SweetenerConfig {
                centering: CenteringMethod::ZeroSum,
                ..SweetenerConfig::default()
            },
            ..MidiState::default()
        };
        for note in 0..128 {
            let step = note as i16 - 69;
            state.note_to_edostep[note] = Some(step);
            state.tuning[note] = 440.0 * 2.0_f32.powf(step as f32 / 41.0);
        }
        state
    }

    fn decode_pb(msg: &[u8]) -> u16 {
        (msg[1] as u16) | ((msg[2] as u16) << 7)
    }

    #[test]
    fn mpe_note_on_rebends_existing_voices_and_lookback_resweetens() {
        let mut state = setup_41edo_state(true);

        // Play root (step 0 -> note 69)
        process_midi(&[0x90, 69, 100], &mut state);
        let v1 = state.note_to_channel[0][69].unwrap();
        assert!((v1.base_semitone_diff - 0.0).abs() < 1e-4);
        assert_eq!(state.class_note_ons[0], 1);

        // Play major third (step 13 -> note 82) and fifth (step 24 -> note 93)
        // and harmonic 7th (step 33 -> note 102)
        process_midi(&[0x90, 82, 100], &mut state);
        process_midi(&[0x90, 93, 100], &mut state);
        state.test_out_log.clear();
        process_midi(&[0x90, 102, 100], &mut state);

        // Existing 3 voices should have received updated pitch bends before the new voice NoteOn
        let pb_msgs: Vec<&Vec<u8>> = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0xE0)
            .collect();
        assert_eq!(pb_msgs.len(), 4); // 3 rebent + 1 new voice

        // Check root voice PB reflects ~ -2.08 cents on 48-semitone range
        let root_pb = pb_msgs
            .iter()
            .find(|m| (m[0] & 0x0F) == v1.chan)
            .expect("root voice rebent");
        let pb_val = decode_pb(root_pb);
        let expected_pb = calculate_pitch_bend(state.current_class_cents[0] / 100.0, 48);
        assert_eq!(pb_val, expected_pb);

        // Immediate Note Off of a different note (82) within lookback_ms re-sweetens remaining triad
        state.test_out_log.clear();
        process_midi(&[0x80, 82, 0], &mut state);
        let rebends_after_off: Vec<&Vec<u8>> = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0xE0)
            .collect();
        assert_eq!(rebends_after_off.len(), 3);

        // Note Off of the most recent Note On (102) must NOT re-sweeten even inside lookback window
        // First trigger a Note On on 82 so 82 is last_note_on_edostep, then release 82 immediately
        process_midi(&[0x90, 82, 100], &mut state);
        state.test_out_log.clear();
        process_midi(&[0x80, 82, 0], &mut state);
        let rebends_same_note: Vec<&Vec<u8>> = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0xE0)
            .collect();
        assert_eq!(rebends_same_note.len(), 0);
    }

    #[test]
    fn multitimbral_pitch_bend_wheel_preserves_sweetening() {
        let mut state = setup_41edo_state(false);
        process_midi(&[0x90, 69, 100], &mut state);
        process_midi(&[0x90, 82, 100], &mut state);
        process_midi(&[0x90, 93, 100], &mut state);
        process_midi(&[0x90, 102, 100], &mut state);

        let v_root = state.note_to_channel[0][69].unwrap();
        let sweet_semis = state.current_class_cents[0] / 100.0;

        // Send +100% pitch bend wheel (16383 -> +1.0 semitone)
        state.test_out_log.clear();
        process_midi(&[0xE0, 0x7F, 0x7F], &mut state);
        let root_pb = state
            .test_out_log
            .iter()
            .find(|m| (m[0] & 0x0F) == v_root.chan && (m[0] & 0xF0) == 0xE0)
            .unwrap();
        let expected_pb = calculate_pitch_bend(
            v_root.base_semitone_diff + sweet_semis + wheel_semitone_shift(16383),
            12,
        );
        assert_eq!(decode_pb(root_pb), expected_pb);
    }

    #[test]
    fn multi_input_chords_sweeten_together_without_note_collision() {
        let mut state = setup_41edo_state(true);
        // Simulate 3 grids sending the EXACT same raw MIDI note (note 16) with different 41-EDO steps:
        // Input 0: step 0 (root 4), Input 1: step 13 (5/4), Input 2: step 24 (3/2)
        state.note_to_edostep[16] = Some(0);
        state.tuning[16] = 440.0;
        state.extra_note_to_edostep[0][16] = Some(13);
        state.extra_tunings[0][16] = 440.0 * 2.0_f32.powf(13.0 / 41.0);
        state.extra_note_to_edostep[1][16] = Some(24);
        state.extra_tunings[1][16] = 440.0 * 2.0_f32.powf(24.0 / 41.0);

        process_midi_from_input(0, &[0x90, 16, 100], &mut state);
        process_midi_from_input(1, &[0x90, 16, 100], &mut state);
        state.test_out_log.clear();
        process_midi_from_input(2, &[0x90, 16, 100], &mut state);

        // All 3 notes coexist on separate channels with no collision
        let v0 = state.note_to_channel[0][16].unwrap();
        let v1 = state.note_to_channel[1][16].unwrap();
        let v2 = state.note_to_channel[2][16].unwrap();
        assert_ne!(v0.chan, v1.chan);
        assert_ne!(v1.chan, v2.chan);
        assert_ne!(v0.chan, v2.chan);

        // All 3 pitch classes active and sweetened as a major triad (PureDyadic)
        assert_eq!(state.class_note_ons[0], 1);
        assert_eq!(state.class_note_ons[13], 1);
        assert_eq!(state.class_note_ons[24], 1);
        assert!(state.last_sweeten_summary.starts_with("Pure Dyadic"));

        // Input 0 and Input 1 voices were both rebent when Input 2 arrived, plus Input 2's initial bend
        let pb_msgs: Vec<&Vec<u8>> = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0xE0)
            .collect();
        assert_eq!(pb_msgs.len(), 3);
    }

    #[test]
    fn sweetener_latch_freezes_tuning_until_unlatched() {
        let mut state = setup_41edo_state(true);

        // Cannot latch when no chord is pressed
        assert!(toggle_sweetener_latch(&mut state).is_err());

        // Hold 4:5:6:7 chord: classes [0, 13, 24, 33] -> notes 69, 82, 93, 102
        process_midi(&[0x90, 69, 100], &mut state);
        process_midi(&[0x90, 82, 100], &mut state);
        process_midi(&[0x90, 93, 100], &mut state);
        process_midi(&[0x90, 102, 100], &mut state);
        let latched_cents = state.current_class_cents;

        // Press 'l' to latch
        assert!(toggle_sweetener_latch(&mut state).is_ok());
        assert!(state.sweetener_latched);
        assert!(state.last_sweeten_summary.starts_with("LATCHED:"));

        // Release the entire chord -> latched cents must remain intact
        for n in [69u8, 82, 93, 102] {
            process_midi(&[0x80, n, 0], &mut state);
        }
        assert_eq!(state.current_class_cents, latched_cents);

        // Play class 13 across 3 different octaves: step -28 (note 41), step 13 (note 82), step 54 (note 123)
        // All 3 octaves must receive the exact same latched cent offset for pitch class 13
        for note in [41u8, 82, 123] {
            state.test_out_log.clear();
            process_midi(&[0x90, note, 100], &mut state);
            assert_eq!(state.current_class_cents, latched_cents);
            let voice = state.note_to_channel[0][note as usize].unwrap();
            let pb = state
                .test_out_log
                .iter()
                .find(|m| (m[0] & 0xF0) == 0xE0)
                .unwrap();
            let expected_pb = calculate_pitch_bend(
                voice.base_semitone_diff + latched_cents[13] / 100.0,
                48,
            );
            assert_eq!(decode_pb(pb), expected_pb);
        }

        // Play an unlatched pitch class (e.g. step 7 -> note 76) -> does not disturb latched cents
        process_midi(&[0x90, 76, 100], &mut state);
        assert_eq!(state.current_class_cents, latched_cents);
        assert_eq!(state.current_class_cents[7], 0.0);

        // Press 'l' again -> unlatches and re-solves currently held notes [7, 13]
        assert!(toggle_sweetener_latch(&mut state).is_ok());
        assert!(!state.sweetener_latched);
        assert!(!state.last_sweeten_summary.starts_with("LATCHED:"));
        assert_ne!(state.current_class_cents, latched_cents);
    }

    #[test]
    fn arp_with_sweetkeys_preserves_chord_sweetening_and_sorts_by_hz() {
        use crate::arp::{ArpMode, ArpTimingMode};

        let mut state = setup_41edo_state(true);
        set_arp_config(
            &mut state,
            ArpConfig {
                enabled: true,
                timing_mode: ArpTimingMode::Ms,
                rate_ms: 100.0,
                mode: ArpMode::Up,
                octaves: 1,
                ..ArpConfig::default()
            },
        );

        // Hold 4:5:6:7 chord (notes 69, 82, 93, 102)
        process_midi(&[0x90, 69, 100], &mut state);
        process_midi(&[0x90, 82, 100], &mut state);
        process_midi(&[0x90, 93, 100], &mut state);
        process_midi(&[0x90, 102, 100], &mut state);

        // Sweetkeys should see all 4 depressed notes, NOT just the 1 sounding arp voice
        assert_eq!(state.arp_sounding_voices.len(), 1);
        assert_eq!(state.class_note_ons[0], 1);
        assert_eq!(state.class_note_ons[13], 1);
        assert_eq!(state.class_note_ons[24], 1);
        assert_eq!(state.class_note_ons[33], 1);
        assert!(state.last_sweeten_summary.starts_with("Pure Dyadic"));

        // Advance past next step; previous note gets NoteOff, next note triggers with chord offset
        let next = state.arp_runtime.next_step_at.unwrap();
        state.test_out_log.clear();
        arp_tick(&mut state, next);
        assert_eq!(state.arp_sounding_voices.len(), 1);
        let note_offs = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0x80)
            .count();
        let note_ons = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0x90)
            .count();
        assert_eq!(note_offs, 1);
        assert_eq!(note_ons, 1);

        // Releasing all keys stops sounding arp voices and resets sweetener state
        state.test_out_log.clear();
        for n in [69u8, 82, 93, 102] {
            process_midi(&[0x80, n, 0], &mut state);
        }
        assert!(state.arp_sounding_voices.is_empty());
        assert!(state.arp_runtime.held_notes.is_empty());
        assert_eq!(state.current_class_cents, [0.0; EDO]);
    }

    #[test]
    fn latch_holds_released_notes_adds_while_held_replaces_after_release_and_clears_on_exit() {
        let mut state = setup_41edo_state(true);
        set_latch_enabled(&mut state, true);

        // Press C(69) and E(82), release C while E is still physically held, then press G(93)
        process_midi(&[0x90, 69, 100], &mut state);
        process_midi(&[0x90, 82, 100], &mut state);
        state.test_out_log.clear();
        process_midi(&[0x80, 69, 0], &mut state);
        // No NoteOff sent and Sweetkeys still sees both classes active
        assert!(state.test_out_log.iter().all(|m| (m[0] & 0xF0) != 0x80));
        assert!(state.note_to_channel[0][69].is_some());
        assert_eq!(state.class_note_ons[0], 1);
        assert_eq!(state.class_note_ons[13], 1);

        // Because E(82) is still physically held, pressing G(93) ADDS to the latched chord
        process_midi(&[0x90, 93, 100], &mut state);
        assert!(state.note_to_channel[0][69].is_some());
        assert!(state.note_to_channel[0][82].is_some());
        assert!(state.note_to_channel[0][93].is_some());
        assert_eq!(state.class_note_ons[24], 1);

        // Release remaining keys -> all 3 remain latched, 0 physically held
        process_midi(&[0x80, 82, 0], &mut state);
        process_midi(&[0x80, 93, 0], &mut state);
        assert!(!state.any_physically_held());
        assert_eq!(state.latched_sustained_count(), 3);

        // Next NoteOn (note 76) ends all 3 prior latched notes and starts fresh with note 76
        state.test_out_log.clear();
        process_midi(&[0x90, 76, 100], &mut state);
        let note_offs = state
            .test_out_log
            .iter()
            .filter(|m| (m[0] & 0xF0) == 0x80)
            .count();
        assert_eq!(note_offs, 3);
        assert!(state.note_to_channel[0][69].is_none());
        assert!(state.note_to_channel[0][82].is_none());
        assert!(state.note_to_channel[0][93].is_none());
        assert!(state.note_to_channel[0][76].is_some());

        // Release note 76 (stays latched), then exit Latch -> note 76 ends immediately
        process_midi(&[0x80, 76, 0], &mut state);
        assert_eq!(state.latched_sustained_count(), 1);
        state.test_out_log.clear();
        set_latch_enabled(&mut state, false);
        assert!(state.note_to_channel[0][76].is_none());
        assert_eq!(state.class_note_ons[7], 0);
        assert_eq!(
            state
                .test_out_log
                .iter()
                .filter(|m| (m[0] & 0xF0) == 0x80)
                .count(),
            1
        );
    }

    #[test]
    fn latch_keeps_arp_and_sweetkeys_alive_after_release() {
        use crate::arp::{ArpMode, ArpTimingMode};

        let mut state = setup_41edo_state(true);
        set_arp_config(
            &mut state,
            ArpConfig {
                enabled: true,
                timing_mode: ArpTimingMode::Ms,
                rate_ms: 100.0,
                mode: ArpMode::Up,
                ..ArpConfig::default()
            },
        );
        set_latch_enabled(&mut state, true);

        // Press and release 4:5:6:7 chord
        for n in [69u8, 82, 93, 102] {
            process_midi(&[0x90, n, 100], &mut state);
        }
        for n in [69u8, 82, 93, 102] {
            process_midi(&[0x80, n, 0], &mut state);
        }
        assert_eq!(state.arp_runtime.held_notes.len(), 4);
        assert_eq!(state.latched_sustained_count(), 4);
        assert!(state.last_sweeten_summary.starts_with("Pure Dyadic"));

        // Pressing a new note after all released replaces the latched arp chord
        process_midi(&[0x90, 76, 100], &mut state);
        assert_eq!(state.arp_runtime.held_notes.len(), 1);
        assert_eq!(state.arp_runtime.held_notes[0].input_note, 76);

        // Exiting latch while note 76 is still physically held keeps note 76 playing;
        // releasing it afterward stops it.
        set_latch_enabled(&mut state, false);
        assert_eq!(state.arp_runtime.held_notes.len(), 1);
        process_midi(&[0x80, 76, 0], &mut state);
        assert!(state.arp_runtime.held_notes.is_empty());
        assert!(state.arp_sounding_voices.is_empty());
    }
}
