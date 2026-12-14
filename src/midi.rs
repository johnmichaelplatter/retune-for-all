use std::time::{Duration, Instant};

use midir::MidiOutputConnection;

use crate::sweetener::{EDO, SweetenerConfig, SweetenerTables};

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
    pub note_to_channel: [Option<ActiveVoice>; 128],
    pub channel_busy: Vec<bool>,
    pub channel_enabled: [bool; 16], // Tracks user-toggled active channels
    pub last_allocated: u8,

    pub tuning: [f32; 128],
    pub pitch_bend_range: u8,
    pub synth_pitch_center: f32,
    pub synth_ref_note: u8,
    pub input_pitch_bend: u16,
    pub is_mpe: bool,

    // Adaptive 41-EDO sweetener state
    pub sweetener_enabled: bool,
    pub sweetener_config: SweetenerConfig,
    pub sweetener_tables: SweetenerTables,
    pub note_to_edostep: [Option<i16>; 128],
    pub class_note_ons: [u8; EDO],
    pub current_class_cents: [f32; EDO],
    pub last_note_on_time: Option<Instant>,
    pub last_note_on_edostep: Option<i16>,
    pub last_sweeten_summary: String,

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
            note_to_channel: [None; 128],
            channel_busy: vec![false; 16],
            channel_enabled: [true; 16],
            last_allocated: 0,
            tuning: [0.0; 128],
            pitch_bend_range: 12,
            synth_pitch_center: 440.0,
            synth_ref_note: 69,
            input_pitch_bend: 8192,
            is_mpe: false,
            sweetener_enabled: false,
            sweetener_config,
            sweetener_tables,
            note_to_edostep: [None; 128],
            class_note_ons: [0; EDO],
            current_class_cents: [0.0; EDO],
            last_note_on_time: None,
            last_note_on_edostep: None,
            last_sweeten_summary: "Inactive".to_string(),
            input_flash: 0,
            output_flash: [0; 16],
            #[cfg(test)]
            test_out_log: Vec::new(),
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

/// Recompute per-class sweetening offsets from the currently active 41-EDO pitch classes.
pub fn recompute_sweetening(state: &mut MidiState) {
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

/// Broadcast updated pitch-bend messages to all currently sounding voices.
pub fn rebend_active_voices(state: &mut MidiState) {
    let mut bends = [(0u8, 0u16); 128];
    let mut count = 0usize;
    for voice in state.note_to_channel.iter().flatten() {
        let pb = compute_voice_pitch_bend(voice, state);
        bends[count] = (voice.chan, pb);
        count += 1;
    }
    for &(chan, pb_val) in &bends[..count] {
        send_midi(
            state,
            &[0xE0 | chan, (pb_val & 0x7F) as u8, (pb_val >> 7) as u8],
        );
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

fn handle_note_on(message: &[u8], state: &mut MidiState, is_mpe: bool) {
    let msg_type = message[0] & 0xF0;
    let input_note = (message[1] & 0x7F) as usize;

    // Release any stale voice already mapped to this input_note to prevent channel/class leaks
    if let Some(old_voice) = state.note_to_channel[input_note].take() {
        state.channel_busy[old_voice.chan as usize] = false;
        if state.sweetener_enabled
            && let Some(step) = old_voice.edostep
        {
            let class = step.rem_euclid(EDO as i16) as usize;
            state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
        }
        send_midi(state, &[0x80 | old_voice.chan, old_voice.sent_note, 0]);
    }

    let target_hz = state.tuning[input_note];
    if target_hz <= 0.0 {
        return;
    }

    let Some(chan) = allocate_channel(state, is_mpe) else {
        return;
    };

    let exact_note =
        state.synth_ref_note as f32 + 12.0 * (target_hz / state.synth_pitch_center).log2();
    let nearest_note = exact_note.round().clamp(0.0, 127.0) as u8;
    let base_semitone_diff = exact_note - nearest_note as f32;

    let edostep = if state.sweetener_enabled {
        state.note_to_edostep[input_note]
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
        recompute_sweetening(state);
        rebend_active_voices(state);
    }

    let voice = ActiveVoice {
        chan,
        sent_note: nearest_note,
        base_semitone_diff,
        edostep,
    };
    let pb_val = compute_voice_pitch_bend(&voice, state);

    state.channel_busy[chan as usize] = true;
    state.note_to_channel[input_note] = Some(voice);
    state.last_allocated = chan;
    state.output_flash[chan as usize] = 5;

    let note_msg = [msg_type | chan, nearest_note, message[2]];
    let pb_msg = [0xE0 | chan, (pb_val & 0x7F) as u8, (pb_val >> 7) as u8];
    if is_mpe {
        send_midi(state, &note_msg);
        send_midi(state, &pb_msg);
    } else {
        send_midi(state, &pb_msg);
        send_midi(state, &note_msg);
    }
}

fn handle_note_off(message: &[u8], state: &mut MidiState) {
    let msg_type = message[0] & 0xF0;
    let input_note = (message[1] & 0x7F) as usize;

    let Some(voice) = state.note_to_channel[input_note].take() else {
        return;
    };
    state.channel_busy[voice.chan as usize] = false;
    send_midi(state, &[msg_type | voice.chan, voice.sent_note, message[2]]);

    if state.sweetener_enabled
        && let Some(step) = voice.edostep
    {
        let class = step.rem_euclid(EDO as i16) as usize;
        state.class_note_ons[class] = state.class_note_ons[class].saturating_sub(1);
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

pub fn process_midi(message: &[u8], state: &mut MidiState) {
    if message.is_empty() {
        return;
    }

    // Trigger UI flash for incoming MIDI
    state.input_flash = 5;

    if state.is_mpe {
        process_mpe_mode(message, state);
    } else {
        process_multitimbral_mode(message, state);
    }
}

fn process_mpe_mode(message: &[u8], state: &mut MidiState) {
    let status = message[0];
    let msg_type = status & 0xF0;

    if message.len() >= 3 && (msg_type == 0x90 || msg_type == 0x80) {
        let is_note_on = msg_type == 0x90 && message[2] > 0;
        if is_note_on {
            handle_note_on(message, state, true);
        } else {
            handle_note_off(message, state);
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

fn process_multitimbral_mode(message: &[u8], state: &mut MidiState) {
    let status = message[0];
    let msg_type = status & 0xF0;

    if message.len() >= 3 && (msg_type == 0x90 || msg_type == 0x80) {
        let is_note_on = msg_type == 0x90 && message[2] > 0;
        if is_note_on {
            handle_note_on(message, state, false);
        } else {
            handle_note_off(message, state);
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
        let v1 = state.note_to_channel[69].unwrap();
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

        let v_root = state.note_to_channel[69].unwrap();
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
}
