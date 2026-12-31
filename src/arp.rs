use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const MIN_BPM: f32 = 1.0;
pub const MAX_BPM: f32 = 999.0;
pub const MIN_RATE_MS: f32 = 5.0;
pub const MAX_RATE_MS: f32 = 60_000.0;
pub const MAX_OCTAVES: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ArpTimingMode {
    #[default]
    Tempo,
    Ms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ArpDivision {
    Whole,
    Half,
    Quarter,
    #[default]
    Eighth,
    Sixteenth,
    ThirtySecond,
}

impl ArpDivision {
    pub const ALL: [ArpDivision; 6] = [
        ArpDivision::Whole,
        ArpDivision::Half,
        ArpDivision::Quarter,
        ArpDivision::Eighth,
        ArpDivision::Sixteenth,
        ArpDivision::ThirtySecond,
    ];

    pub fn beats(self) -> f64 {
        match self {
            ArpDivision::Whole => 4.0,
            ArpDivision::Half => 2.0,
            ArpDivision::Quarter => 1.0,
            ArpDivision::Eighth => 0.5,
            ArpDivision::Sixteenth => 0.25,
            ArpDivision::ThirtySecond => 0.125,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ArpDivision::Whole => "Whole  ",
            ArpDivision::Half => "Half   ",
            ArpDivision::Quarter => "Quarter",
            ArpDivision::Eighth => "Eighth ",
            ArpDivision::Sixteenth => "16th   ",
            ArpDivision::ThirtySecond => "32nd   ",
        }
    }

    pub fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = Self::ALL.iter().position(|&d| d == self).unwrap_or(0) as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ArpMode {
    #[default]
    Up,
    Down,
    UpDown,
    DownUp,
    PlayOrder,
    Random,
    Walk,
    RandomOnce,
    ChordRep,
}

impl ArpMode {
    pub const ALL: [ArpMode; 9] = [
        ArpMode::Up,
        ArpMode::Down,
        ArpMode::UpDown,
        ArpMode::DownUp,
        ArpMode::PlayOrder,
        ArpMode::Random,
        ArpMode::Walk,
        ArpMode::RandomOnce,
        ArpMode::ChordRep,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ArpMode::Up => "Up        ",
            ArpMode::Down => "Down      ",
            ArpMode::UpDown => "UpDown    ",
            ArpMode::DownUp => "DownUp    ",
            ArpMode::PlayOrder => "PlayOrder ",
            ArpMode::Random => "Random    ",
            ArpMode::Walk => "Walk      ",
            ArpMode::RandomOnce => "RandomOnce",
            ArpMode::ChordRep => "ChordRep  ",
        }
    }

    pub fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len() as isize;
        let idx = Self::ALL.iter().position(|&m| m == self).unwrap_or(0) as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArpConfig {
    pub enabled: bool,
    pub timing_mode: ArpTimingMode,
    pub bpm: f32,
    pub division: ArpDivision,
    pub triplet: bool,
    pub dotted: bool,
    pub rate_ms: f32,
    pub mode: ArpMode,
    pub octaves: u8,
}

impl Default for ArpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            timing_mode: ArpTimingMode::Tempo,
            bpm: 120.0,
            division: ArpDivision::Eighth,
            triplet: false,
            dotted: false,
            rate_ms: 250.0,
            mode: ArpMode::Up,
            octaves: 0,
        }
    }
}

impl ArpConfig {
    pub fn step_duration_ms(&self) -> f64 {
        let raw_ms = match self.timing_mode {
            ArpTimingMode::Tempo => {
                let bpm = if self.bpm.is_finite() {
                    self.bpm.clamp(MIN_BPM, MAX_BPM) as f64
                } else {
                    120.0
                };
                let mut beats = self.division.beats();
                if self.dotted {
                    beats *= 1.5;
                }
                if self.triplet {
                    beats *= 2.0 / 3.0;
                }
                (60_000.0 / bpm) * beats
            }
            ArpTimingMode::Ms => {
                if self.rate_ms.is_finite() {
                    self.rate_ms.clamp(MIN_RATE_MS, MAX_RATE_MS) as f64
                } else {
                    250.0
                }
            }
        };
        raw_ms.clamp(MIN_RATE_MS as f64, MAX_RATE_MS as f64)
    }

    pub fn step_duration(&self) -> Duration {
        Duration::from_secs_f64(self.step_duration_ms() / 1000.0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HeldArpNote {
    pub input_idx: usize,
    pub input_note: u8,
    pub velocity: u8,
    pub press_seq: u64,
    pub edostep: Option<i16>,
}

/// A resolved arpeggiator event: which held note to trigger and how many octaves above base pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArpTrigger {
    pub input_idx: usize,
    pub input_note: u8,
    pub velocity: u8,
    pub octave_shift: u8,
}

/// Lightweight deterministic SplitMix64 PRNG (zero external dependencies).
#[derive(Debug, Clone)]
pub struct SimpleRng {
    state: u64,
}

impl SimpleRng {
    pub fn from_clock() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E37_79B9_7F4A_7C15);
        Self::with_seed(nanos ^ 0xA5A5_5A5A_1234_5678)
    }

    pub fn with_seed(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound <= 1 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

#[derive(Debug, Clone)]
pub struct ArpRuntime {
    pub held_notes: Vec<HeldArpNote>,
    pub next_press_seq: u64,
    pub step_index: usize,
    pub walk_index: usize,
    pub random_once_order: Vec<usize>,
    pub random_once_dirty: bool,
    pub next_step_at: Option<Instant>,
    pub rng: SimpleRng,
}

impl Default for ArpRuntime {
    fn default() -> Self {
        Self {
            held_notes: Vec::new(),
            next_press_seq: 0,
            step_index: 0,
            walk_index: 0,
            random_once_order: Vec::new(),
            random_once_dirty: true,
            next_step_at: None,
            rng: SimpleRng::from_clock(),
        }
    }
}

impl ArpRuntime {
    pub fn reset_pattern(&mut self) {
        self.step_index = 0;
        self.walk_index = 0;
        self.random_once_order.clear();
        self.random_once_dirty = true;
    }

    pub fn clear_all(&mut self) {
        self.held_notes.clear();
        self.next_step_at = None;
        self.reset_pattern();
    }

    pub fn mark_chord_changed(&mut self) {
        self.random_once_dirty = true;
    }

    fn ensure_random_once_order(&mut self, len: usize) {
        if !self.random_once_dirty && self.random_once_order.len() == len {
            return;
        }
        self.random_once_order = (0..len).collect();
        for i in (1..len).rev() {
            let j = self.rng.next_usize(i + 1);
            self.random_once_order.swap(i, j);
        }
        self.random_once_dirty = false;
    }

    /// Computes the notes to trigger for the current step and advances the internal cursor.
    /// `hz_for_note` must return the outgoing frequency in Hz for each `(input_idx, input_note)`.
    pub fn next_triggers(
        &mut self,
        config: &ArpConfig,
        mut hz_for_note: impl FnMut(usize, u8) -> f32,
    ) -> Vec<ArpTrigger> {
        if self.held_notes.is_empty() {
            return Vec::new();
        }

        // Build pitch-ordered list of currently held notes using their outgoing Hz.
        let mut sorted: Vec<(f32, HeldArpNote)> = self
            .held_notes
            .iter()
            .copied()
            .map(|n| (hz_for_note(n.input_idx, n.input_note), n))
            .collect();
        sorted.sort_by(|(hz_a, a), (hz_b, b)| {
            hz_a.total_cmp(hz_b)
                .then_with(|| a.input_idx.cmp(&b.input_idx))
                .then_with(|| a.input_note.cmp(&b.input_note))
        });

        let n = sorted.len();
        let num_octs = config.octaves.min(MAX_OCTAVES) as usize + 1;

        let make_trigger = |note: HeldArpNote, octave_shift: u8| ArpTrigger {
            input_idx: note.input_idx,
            input_note: note.input_note,
            velocity: note.velocity,
            octave_shift,
        };

        match config.mode {
            ArpMode::Up => {
                let total = n * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / n) as u8;
                let idx = pos % n;
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(sorted[idx].1, oct)]
            }
            ArpMode::Down => {
                let total = n * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / n) as u8;
                let idx = n - 1 - (pos % n);
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(sorted[idx].1, oct)]
            }
            ArpMode::UpDown => {
                let base_len = if n == 1 { 1 } else { 2 * n - 2 };
                let total = base_len * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / base_len) as u8;
                let within = pos % base_len;
                let idx = if within < n {
                    within
                } else {
                    2 * n - 2 - within
                };
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(sorted[idx].1, oct)]
            }
            ArpMode::DownUp => {
                let base_len = if n == 1 { 1 } else { 2 * n - 2 };
                let total = base_len * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / base_len) as u8;
                let within = pos % base_len;
                let idx = if within < n {
                    n - 1 - within
                } else {
                    within - (n - 1)
                };
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(sorted[idx].1, oct)]
            }
            ArpMode::PlayOrder => {
                let mut by_press = self.held_notes.clone();
                by_press.sort_by_key(|note| note.press_seq);
                let total = n * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / n) as u8;
                let idx = pos % n;
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(by_press[idx], oct)]
            }
            ArpMode::Random => {
                let total = n * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / n) as u8;
                let idx = self.rng.next_usize(n);
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(sorted[idx].1, oct)]
            }
            ArpMode::Walk => {
                let total = n * num_octs;
                let cur = self.walk_index.min(total - 1);
                let oct = (cur / n) as u8;
                let idx = cur % n;
                let trigger = make_trigger(sorted[idx].1, oct);
                let delta = match self.rng.next_usize(11) {
                    0 | 1 | 2 | 3 | 4 => -1, // 45.4 %  probability (0 thru 4)
                    5 => 0,      // 9 % probability
                    _ => 1,      // 45.4 % probability (6 thru 10)
                };
                self.walk_index = (cur as isize + delta).clamp(0, total as isize - 1) as usize;
                vec![trigger]
            }
            ArpMode::RandomOnce => {
                self.ensure_random_once_order(n);
                let total = n * num_octs;
                let pos = self.step_index % total;
                let oct = (pos / n) as u8;
                let idx = self.random_once_order[pos % n];
                self.step_index = pos.wrapping_add(1) % total;
                vec![make_trigger(sorted[idx].1, oct)]
            }
            ArpMode::ChordRep => {
                let oct = (self.step_index % num_octs) as u8;
                self.step_index = (self.step_index + 1) % num_octs;
                sorted
                    .into_iter()
                    .map(|(_, note)| make_trigger(note, oct))
                    .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_held(entries: &[(u8, u64)]) -> Vec<HeldArpNote> {
        entries
            .iter()
            .map(|&(note, seq)| HeldArpNote {
                input_idx: 0,
                input_note: note,
                velocity: 100,
                press_seq: seq,
                edostep: None,
            })
            .collect()
    }

    fn collect_seq(
        runtime: &mut ArpRuntime,
        config: &ArpConfig,
        count: usize,
        hz_fn: impl Fn(usize, u8) -> f32,
    ) -> Vec<Vec<(u8, u8)>> {
        (0..count)
            .map(|_| {
                runtime
                    .next_triggers(config, &hz_fn)
                    .into_iter()
                    .map(|t| (t.input_note, t.octave_shift))
                    .collect()
            })
            .collect()
    }

    #[test]
    fn timing_math_tempo_triplet_dotted_and_ms() {
        let mut cfg = ArpConfig {
            timing_mode: ArpTimingMode::Tempo,
            bpm: 120.0,
            division: ArpDivision::Quarter,
            triplet: false,
            dotted: false,
            rate_ms: 175.0,
            ..ArpConfig::default()
        };
        assert!((cfg.step_duration_ms() - 500.0).abs() < 1e-6);

        cfg.division = ArpDivision::Eighth;
        assert!((cfg.step_duration_ms() - 250.0).abs() < 1e-6);

        cfg.dotted = true;
        assert!((cfg.step_duration_ms() - 375.0).abs() < 1e-6);

        cfg.dotted = false;
        cfg.triplet = true;
        assert!((cfg.step_duration_ms() - (500.0 / 3.0)).abs() < 1e-6);

        cfg.timing_mode = ArpTimingMode::Ms;
        assert!((cfg.step_duration_ms() - 175.0).abs() < 1e-6);

        cfg.rate_ms = 0.0;
        assert_eq!(cfg.step_duration_ms(), MIN_RATE_MS as f64);
    }

    #[test]
    fn sorts_by_outgoing_pitch_not_raw_midi_note() {
        // Deliberately invert raw MIDI order vs outgoing Hz:
        // note 10 -> 400 Hz (highest), note 20 -> 200 Hz (lowest), note 30 -> 300 Hz (middle)
        let hz_fn = |_: usize, note: u8| match note {
            10 => 400.0,
            20 => 200.0,
            30 => 300.0,
            _ => 100.0,
        };
        let mut rt = ArpRuntime {
            held_notes: make_held(&[(10, 1), (30, 2), (20, 3)]),
            rng: SimpleRng::with_seed(42),
            ..ArpRuntime::default()
        };

        let up_cfg = ArpConfig {
            mode: ArpMode::Up,
            octaves: 1,
            ..ArpConfig::default()
        };
        let seq = collect_seq(&mut rt, &up_cfg, 6, hz_fn);
        assert_eq!(
            seq,
            vec![
                vec![(20, 0)],
                vec![(30, 0)],
                vec![(10, 0)],
                vec![(20, 1)],
                vec![(30, 1)],
                vec![(10, 1)],
            ]
        );
    }

    #[test]
    fn down_updown_downup_playorder_and_chordrep_patterns() {
        let hz = |_: usize, n: u8| n as f32 * 10.0;
        // Notes pressed in order: 30, 10, 20; pitch order: 10, 20, 30
        let held = make_held(&[(30, 1), (10, 2), (20, 3)]);

        let mut rt = ArpRuntime {
            held_notes: held.clone(),
            rng: SimpleRng::with_seed(7),
            ..ArpRuntime::default()
        };
        let down = collect_seq(
            &mut rt,
            &ArpConfig {
                mode: ArpMode::Down,
                octaves: 1,
                ..ArpConfig::default()
            },
            6,
            hz,
        );
        assert_eq!(
            down,
            vec![
                vec![(30, 0)],
                vec![(20, 0)],
                vec![(10, 0)],
                vec![(30, 1)],
                vec![(20, 1)],
                vec![(10, 1)],
            ]
        );

        rt.reset_pattern();
        let up_down = collect_seq(
            &mut rt,
            &ArpConfig {
                mode: ArpMode::UpDown,
                octaves: 1,
                ..ArpConfig::default()
            },
            8,
            hz,
        );
        assert_eq!(
            up_down,
            vec![
                vec![(10, 0)],
                vec![(20, 0)],
                vec![(30, 0)],
                vec![(20, 0)],
                vec![(10, 1)],
                vec![(20, 1)],
                vec![(30, 1)],
                vec![(20, 1)],
            ]
        );

        rt.reset_pattern();
        let down_up = collect_seq(
            &mut rt,
            &ArpConfig {
                mode: ArpMode::DownUp,
                octaves: 0,
                ..ArpConfig::default()
            },
            5,
            hz,
        );
        assert_eq!(
            down_up,
            vec![
                vec![(30, 0)],
                vec![(20, 0)],
                vec![(10, 0)],
                vec![(20, 0)],
                vec![(30, 0)],
            ]
        );

        rt.reset_pattern();
        let play_order = collect_seq(
            &mut rt,
            &ArpConfig {
                mode: ArpMode::PlayOrder,
                octaves: 1,
                ..ArpConfig::default()
            },
            6,
            hz,
        );
        assert_eq!(
            play_order,
            vec![
                vec![(30, 0)],
                vec![(10, 0)],
                vec![(20, 0)],
                vec![(30, 1)],
                vec![(10, 1)],
                vec![(20, 1)],
            ]
        );

        rt.reset_pattern();
        let chord_rep = collect_seq(
            &mut rt,
            &ArpConfig {
                mode: ArpMode::ChordRep,
                octaves: 2,
                ..ArpConfig::default()
            },
            4,
            hz,
        );
        assert_eq!(
            chord_rep,
            vec![
                vec![(10, 0), (20, 0), (30, 0)],
                vec![(10, 1), (20, 1), (30, 1)],
                vec![(10, 2), (20, 2), (30, 2)],
                vec![(10, 0), (20, 0), (30, 0)],
            ]
        );
    }

    #[test]
    fn random_once_repeats_permutation_and_walk_steps_by_at_most_one() {
        let hz = |_: usize, n: u8| n as f32 * 10.0;
        let held = make_held(&[(10, 1), (20, 2), (30, 3), (40, 4)]);
        let mut rt = ArpRuntime {
            held_notes: held,
            rng: SimpleRng::with_seed(12345),
            ..ArpRuntime::default()
        };

        let ro_cfg = ArpConfig {
            mode: ArpMode::RandomOnce,
            octaves: 1,
            ..ArpConfig::default()
        };
        let seq = collect_seq(&mut rt, &ro_cfg, 16, hz);
        // First 4 notes are a permutation of [10,20,30,40] at octave 0
        let first_bar: Vec<u8> = seq[0..4].iter().map(|v| v[0].0).collect();
        let second_bar: Vec<u8> = seq[4..8].iter().map(|v| v[0].0).collect();
        let third_bar: Vec<u8> = seq[8..12].iter().map(|v| v[0].0).collect();
        let mut sorted_bar = first_bar.clone();
        sorted_bar.sort_unstable();
        assert_eq!(sorted_bar, vec![10, 20, 30, 40]);
        assert_eq!(first_bar, second_bar); // repeated one octave up
        assert!(seq[4..8].iter().all(|v| v[0].1 == 1));
        assert_eq!(first_bar, third_bar); // repeated again back at octave 0

        // Walk moves by at most 1 pitch step in the expanded 8-note pool
        let walk_cfg = ArpConfig {
            mode: ArpMode::Walk,
            octaves: 1,
            ..ArpConfig::default()
        };
        rt.reset_pattern();
        let pool: Vec<(u8, u8)> = vec![
            (10, 0),
            (20, 0),
            (30, 0),
            (40, 0),
            (10, 1),
            (20, 1),
            (30, 1),
            (40, 1),
        ];
        let walk_seq = collect_seq(&mut rt, &walk_cfg, 40, hz);
        let positions: Vec<usize> = walk_seq
            .iter()
            .map(|v| pool.iter().position(|p| *p == v[0]).unwrap())
            .collect();
        for pair in positions.windows(2) {
            let diff = pair[0].abs_diff(pair[1]);
            assert!(diff <= 1, "walk jumped by {diff} from {} to {}", pair[0], pair[1]);
        }

        // Random visits octaves 0 and 1 in blocks of n = 4
        let rand_cfg = ArpConfig {
            mode: ArpMode::Random,
            octaves: 1,
            ..ArpConfig::default()
        };
        rt.reset_pattern();
        let rand_seq = collect_seq(&mut rt, &rand_cfg, 8, hz);
        assert!(rand_seq[0..4].iter().all(|v| v[0].1 == 0));
        assert!(rand_seq[4..8].iter().all(|v| v[0].1 == 1));
    }
}
