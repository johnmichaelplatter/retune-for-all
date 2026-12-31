use std::collections::BTreeMap;
use std::fs;
use std::io::{Write, stdin, stdout};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::arp::ArpConfig;
use crate::midi::{MidiState, resync_arp_held_sweetener};
use crate::sweetener::{
    CenteringMethod, EDO, EdostepInputMode, SweetenScaling, SweetenerConfig, SweetenerTables,
};

pub struct GridMapPreset {
    pub ref_hz: f32,
    pub horiz_step: i32,
    pub capo: i32,
    pub octave: i32,
    pub open_strings: [i32; 8],
}

pub const DEFAULT_41EDO_GRID_PRESET: GridMapPreset = GridMapPreset {
    ref_hz: 260.89,
    horiz_step: 2,
    capo: 0,
    octave: 0,
    open_strings: [13, 0, -17, -28, -41, -52, -65, -82],
};

pub fn preset_for_grid_map(mode: EdostepInputMode) -> GridMapPreset {
    match mode {
        EdostepInputMode::QtrFifths => GridMapPreset {
            ref_hz: 260.89,
            horiz_step: 6,
            capo: 4,
            octave: 0,
            open_strings: [4, 3, 2, 1, 0, -1, -2, -3],
        },
        EdostepInputMode::VMaj3rdsKite => GridMapPreset {
            ref_hz: 260.89,
            horiz_step: 2,
            capo: 0,
            octave: 0,
            open_strings: [13, 0, -13, -26, -39, -52, -65, -78],
        },
        EdostepInputMode::FourthsFull41 => GridMapPreset {
            ref_hz: 260.89,
            horiz_step: 1,
            capo: 0,
            octave: 0,
            open_strings: [53, 36, 19, 2, -15, -32, -49, -66],
        },
        EdostepInputMode::GuitarGrid => DEFAULT_41EDO_GRID_PRESET,
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct PresetEqualDivision {
    pub divisions: String,
    pub interval_to_divide: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct PresetGuitarGrid {
    #[serde(default)] // Ensures older preset files still load (defaults to false)
    pub is_ji: bool,
    pub edo: String,
    pub ref_hz: String,
    pub horiz_step: String,
    pub capo: String,
    pub octave: String,
    pub unequal_frets_on: bool,
    pub unequal_frets: Vec<String>,
    pub open_strings: Vec<String>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct PresetFile {
    pub scl: String,
    pub kbm: String,
}

pub const DEFAULT_HORZ_OFFSET_2: i32 = 9;
pub const DEFAULT_HORZ_OFFSET_3: i32 = 18;

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct PresetSweetened41 {
    pub strength: f32,
    pub centering: CenteringMethod,
    pub scaling: SweetenScaling,
    pub temper_meantone: bool,
    pub odd_limit: u8,
    pub lookback_ms: u64,
    pub input_mode: EdostepInputMode,
    pub ref_midi: u8,
    pub ref_hz: f32,
    pub input_device_2: String,
    pub input_device_3: String,
    pub horz_offset_2: i32,
    pub horz_offset_3: i32,
}

impl Default for PresetSweetened41 {
    fn default() -> Self {
        SweetenerConfig::default().into()
    }
}

impl From<SweetenerConfig> for PresetSweetened41 {
    fn from(c: SweetenerConfig) -> Self {
        Self {
            strength: c.strength,
            centering: c.centering,
            scaling: c.scaling,
            temper_meantone: c.temper_meantone,
            odd_limit: c.odd_limit,
            lookback_ms: c.lookback_ms,
            input_mode: c.input_mode,
            ref_midi: c.ref_midi,
            ref_hz: c.ref_hz,
            input_device_2: String::new(),
            input_device_3: String::new(),
            horz_offset_2: DEFAULT_HORZ_OFFSET_2,
            horz_offset_3: DEFAULT_HORZ_OFFSET_3,
        }
    }
}

impl From<PresetSweetened41> for SweetenerConfig {
    fn from(p: PresetSweetened41) -> Self {
        Self {
            strength: p.strength,
            centering: p.centering,
            scaling: p.scaling,
            temper_meantone: p.temper_meantone,
            odd_limit: p.odd_limit,
            lookback_ms: p.lookback_ms,
            input_mode: p.input_mode,
            ref_midi: p.ref_midi,
            ref_hz: p.ref_hz,
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Preset {
    pub input_device: String,
    pub output_device: String,
    pub output_type: String,
    pub pb_range: u8,
    pub channels_out: Vec<usize>,
    pub active: String,
    pub equal_division: PresetEqualDivision,
    pub guitar_grid: PresetGuitarGrid,
    pub file: PresetFile,
    #[serde(default)]
    pub sweetened_41: Option<PresetSweetened41>,
    #[serde(default)]
    pub arp: Option<ArpConfig>,
}

pub type PresetsConfig = BTreeMap<String, Preset>;

pub fn load_presets_from_file() -> PresetsConfig {
    if let Ok(content) = fs::read_to_string("presets.yml") {
        serde_saphyr::from_str(&content).unwrap_or_default()
    } else {
        BTreeMap::new()
    }
}

pub fn save_presets_to_file(presets: &PresetsConfig) -> Result<(), String> {
    let content = serde_saphyr::to_string(presets).map_err(|e| e.to_string())?;
    fs::write("presets.yml", content).map_err(|e| e.to_string())?;
    Ok(())
}

pub struct Kbm {
    pub map_size: i32, pub first_note: i32, pub last_note: i32,
    pub middle_note: i32, pub ref_note: i32, pub ref_freq: f32,
    pub formal_octave: i32, pub mapping: Vec<Option<i32>>, 
}

pub fn prompt_input(prompt: &str) -> String {
    print!("{}", prompt);
    stdout().flush().unwrap();
    let mut s = String::new();
    stdin().read_line(&mut s).unwrap();
    s.trim().to_string()
}

pub fn parse_interval(token: &str) -> Result<f32, String> {
    if token.contains('.') {
        let cents: f32 = token.parse().map_err(|_| "Invalid cents".to_string())?;
        Ok(2.0_f32.powf(cents / 1200.0))
    } else if token.contains('/') {
        let mut parts = token.split('/');
        let num: f32 = parts.next().unwrap_or("").parse().map_err(|_| "Invalid numerator".to_string())?;
        let den: f32 = parts.next().unwrap_or("").parse().map_err(|_| "Invalid denominator".to_string())?;
        if den == 0.0 { return Err("Denominator cannot be 0".to_string()); }
        Ok(num / den)
    } else if token.contains('\\') {
        let mut parts = token.split('\\');
        let steps: f32 = parts.next().unwrap_or("").parse().map_err(|_| "Invalid steps".to_string())?;
        let edo: f32 = parts.next().unwrap_or("").parse().map_err(|_| "Invalid edo".to_string())?;
        if edo < 2.0 { return Err("EDO expression must have base greater than 1 edo".to_string()); }
        Ok(2.0_f32.powf(steps/edo))
    } else {
        token.parse::<f32>().map_err(|_| "Invalid interval ratio".to_string())
    }
}

fn disable_sweetener(state: &mut MidiState) {
    state.sweetener_enabled = false;
    state.sweetener_latched = false;
    state.latched_classes.clear();
    state.note_to_edostep = [None; 128];
    state.extra_tunings = [[0.0; 128]; 2];
    state.extra_note_to_edostep = [[None; 128]; 2];
    state.class_note_ons = [0; EDO];
    state.current_class_cents = [0.0; EDO];
    state.last_note_on_time = None;
    state.last_note_on_edostep = None;
    state.last_sweeten_summary = "Inactive".to_string();
}

pub fn apply_sweetened_41_tuning(
    state_mutex: Arc<Mutex<MidiState>>,
    mut config: SweetenerConfig,
    extra_offsets: [i32; 2],
) -> Result<String, String> {
    let preset = preset_for_grid_map(config.input_mode);
    let horiz = [preset.horiz_step];

    let (new_tuning, new_note_to_edostep) = compute_edo_grid_mapping_parsed(
        EDO as f32,
        preset.ref_hz,
        &preset.open_strings,
        &horiz,
        preset.capo,
        preset.octave,
    )?;
    let (tuning_2, steps_2) = compute_edo_grid_mapping_parsed(
        EDO as f32,
        preset.ref_hz,
        &preset.open_strings,
        &horiz,
        preset.capo + extra_offsets[0],
        preset.octave,
    )?;
    let (tuning_3, steps_3) = compute_edo_grid_mapping_parsed(
        EDO as f32,
        preset.ref_hz,
        &preset.open_strings,
        &horiz,
        preset.capo + extra_offsets[1],
        preset.octave,
    )?;

    config.ref_hz = preset.ref_hz;

    let mut state = state_mutex.lock().unwrap();
    let rebuilt = SweetenerTables::new(config.odd_limit);
    if state.sweetener_tables.odd_limit() != rebuilt.odd_limit() {
        state.sweetener_tables = rebuilt;
    }

    let summary = format!(
        "Applied Sweetkeys (41 EDO) Grid Map: {:?} (Capo {}, +{} / +{}, {:.2} Hz)",
        config.input_mode, preset.capo, extra_offsets[0], extra_offsets[1], preset.ref_hz
    );

    state.tuning = new_tuning;
    state.extra_tunings = [tuning_2, tuning_3];
    state.note_to_edostep = new_note_to_edostep;
    state.extra_note_to_edostep = [steps_2, steps_3];
    state.sweetener_config = config;
    state.sweetener_enabled = true;
    state.sweetener_latched = false;
    state.latched_classes.clear();
    state.class_note_ons = [0; EDO];
    state.current_class_cents = [0.0; EDO];
    state.last_note_on_time = None;
    state.last_note_on_edostep = None;
    state.last_sweeten_summary = "Ready (41-EDO)".to_string();
    resync_arp_held_sweetener(&mut state);

    Ok(summary)
}

fn compute_edo_grid_mapping_parsed(
    edo: f32,
    ref_pitch: f32,
    parsed_open: &[i32; 8],
    parsed_horiz: &[i32],
    capo: i32,
    octave: i32,
) -> Result<([f32; 128], [Option<i16>; 128]), String> {
    if ref_pitch <= 0.0 || !ref_pitch.is_finite() {
        return Err("Ref Pitch must be a positive finite number".into());
    }
    if parsed_horiz.is_empty() {
        return Err("No horizontal steps provided".into());
    }

    let calc_horiz_offset = |fret: i32| -> i32 {
        let mut offset = 0;
        if fret > 0 {
            for i in 0..fret {
                offset += parsed_horiz[i as usize % parsed_horiz.len()];
            }
        } else if fret < 0 {
            for i in fret..0 {
                offset -= parsed_horiz[i.rem_euclid(parsed_horiz.len() as i32) as usize];
            }
        }
        offset
    };

    let mut new_tuning = [0.0_f32; 128];
    let mut new_steps = [None; 128];
    for (row, &open_step) in parsed_open.iter().enumerate() {
        for col in 0..9i32 {
            let midi_note = (row as i32) * 16 + col;
            if midi_note < 128 {
                let h_offset = calc_horiz_offset(col + capo);
                let total_edo_steps = open_step + h_offset + (octave * edo as i32);
                new_steps[midi_note as usize] = Some(total_edo_steps as i16);
                new_tuning[midi_note as usize] =
                    ref_pitch * 2.0_f32.powf(total_edo_steps as f32 / edo);
            }
        }
    }
    Ok((new_tuning, new_steps))
}

fn compute_edo_grid_mapping(
    edo: f32,
    ref_pitch: f32,
    open_strings: &[String; 8],
    horiz_steps: &[String],
    capo: i32,
    octave: i32,
) -> Result<([f32; 128], [Option<i16>; 128]), String> {
    let mut parsed_open = [0i32; 8];
    for i in 0..8 {
        parsed_open[i] = open_strings[i]
            .parse()
            .map_err(|_| format!("Invalid Open String {}", i + 1))?;
    }

    let mut parsed_horiz = Vec::new();
    for h in horiz_steps {
        parsed_horiz.push(h.parse::<i32>().map_err(|_| "Invalid Horiz Step")?);
    }

    compute_edo_grid_mapping_parsed(edo, ref_pitch, &parsed_open, &parsed_horiz, capo, octave)
}

#[allow(clippy::too_many_arguments)]
pub fn apply_sweetened_41_grid_tuning(
    state_mutex: Arc<Mutex<MidiState>>,
    mut config: SweetenerConfig,
    ref_pitch_str: &str,
    open_strings: &[String; 8],
    horiz_steps: &[String],
    capo_str: &str,
    octave_str: &str,
    extra_offsets: [i32; 2],
) -> Result<String, String> {
    let ref_pitch: f32 = ref_pitch_str.parse().map_err(|_| "Invalid Ref Pitch")?;
    let capo: i32 = capo_str.parse().map_err(|_| "Invalid Capo")?;
    let octave: i32 = octave_str.parse().map_err(|_| "Invalid Octave")?;

    let (new_tuning, new_note_to_edostep) =
        compute_edo_grid_mapping(EDO as f32, ref_pitch, open_strings, horiz_steps, capo, octave)?;
    let (tuning_2, steps_2) = compute_edo_grid_mapping(
        EDO as f32,
        ref_pitch,
        open_strings,
        horiz_steps,
        capo + extra_offsets[0],
        octave,
    )?;
    let (tuning_3, steps_3) = compute_edo_grid_mapping(
        EDO as f32,
        ref_pitch,
        open_strings,
        horiz_steps,
        capo + extra_offsets[1],
        octave,
    )?;

    config.input_mode = EdostepInputMode::GuitarGrid;
    config.ref_hz = ref_pitch;

    let mut state = state_mutex.lock().unwrap();
    let rebuilt = SweetenerTables::new(config.odd_limit);
    if state.sweetener_tables.odd_limit() != rebuilt.odd_limit() {
        state.sweetener_tables = rebuilt;
    }

    state.tuning = new_tuning;
    state.extra_tunings = [tuning_2, tuning_3];
    state.note_to_edostep = new_note_to_edostep;
    state.extra_note_to_edostep = [steps_2, steps_3];
    state.sweetener_config = config;
    state.sweetener_enabled = true;
    state.sweetener_latched = false;
    state.latched_classes.clear();
    state.class_note_ons = [0; EDO];
    state.current_class_cents = [0.0; EDO];
    state.last_note_on_time = None;
    state.last_note_on_edostep = None;
    state.last_sweeten_summary = "Ready (41-EDO Grid)".to_string();
    resync_arp_held_sweetener(&mut state);

    Ok(format!(
        "Applied Sweetkeys (41 EDO) Guitar Grid (Capo {}, +{} / +{}, Oct {}, {:.2} Hz)",
        capo, extra_offsets[0], extra_offsets[1], octave, ref_pitch
    ))
}

pub fn apply_equal_division(state_mutex: Arc<Mutex<MidiState>>, divisions_str: &str, interval_str: &str) -> Result<String, String> {
    let divisions: f32 = divisions_str.parse().map_err(|_| "Invalid divisions integer")?;
    if divisions <= 0.0 { return Err("Divisions must be > 0".into()); }

    let ratio = parse_interval(interval_str)?;
    if ratio <= 0.0 { return Err("Interval ratio must be > 0".into()); }

    let mut state = state_mutex.lock().unwrap();
    disable_sweetener(&mut state);
    let pitch_ref = state.synth_ref_note as f32;
    let pitch_center = state.synth_pitch_center;

    for i in 0..128 {
        state.tuning[i] = pitch_center * ratio.powf((i as f32 - pitch_ref) / divisions);
    }

    Ok(format!("Applied Equal Division: {} steps of {}", divisions_str, interval_str))
}

#[allow(clippy::too_many_arguments)]
pub fn apply_grid_tuning(
    state_mutex: Arc<Mutex<MidiState>>,
    is_ji: bool,
    is_unequal: bool, // NEW PARAMETER
    edo_str: &str,
    ref_pitch_str: &str,
    open_strings: &[String; 8],
    horiz_steps: &[String],
    capo_str: &str,
    octave_str: &str
) -> Result<String, String> {
    let ref_pitch: f32 = ref_pitch_str.parse().map_err(|_| "Invalid Ref Pitch")?;
    let capo: i32 = capo_str.parse().map_err(|_| "Invalid Capo")?;
    let octave: i32 = octave_str.parse().map_err(|_| "Invalid Octave")?;

    let mut new_tuning = [0.0; 128]; 

    if is_ji {
        // --- JI MODE MULTIPLICATIVE LOGIC ---
        let mut parsed_open = [0.0; 8];
        for i in 0..8 { 
            parsed_open[i] = parse_interval(&open_strings[i]).map_err(|e| format!("Open String {}: {}", i+1, e))?; 
        }

        let mut parsed_horiz = Vec::new();
        for h in horiz_steps { 
            parsed_horiz.push(parse_interval(h).map_err(|e| format!("Horiz Step Error: {}", e))?); 
        }
        if parsed_horiz.is_empty() { return Err("No horizontal steps provided".into()); }

        let calc_horiz_ratio = |fret: i32| -> f32 {
            let mut ratio = 1.0;
            if fret > 0 { 
                for i in 0..fret { 
                    if is_unequal {
                        ratio = parsed_horiz[i as usize % parsed_horiz.len()];
                    } else {
                        ratio *= parsed_horiz[i as usize % parsed_horiz.len()];
                    }
                } 
            } else if fret < 0 { 
                for i in fret..0 { 
                    if is_unequal {
                        ratio = parsed_horiz[i.rem_euclid(parsed_horiz.len() as i32) as usize];
                    } else {
                        ratio /= parsed_horiz[i.rem_euclid(parsed_horiz.len() as i32) as usize];
                    }
                } 
            }
            ratio
        };

        for row in 0..8 {
            for col in 0..9 {
                let midi_note = row * 16 + col;
                if midi_note < 128 {
                    let h_ratio = calc_horiz_ratio(col + capo);
                    new_tuning[midi_note as usize] = ref_pitch * parsed_open[row as usize] * h_ratio * 2.0_f32.powi(octave);
                }
            }
        }
        
        let mut state = state_mutex.lock().unwrap();
        disable_sweetener(&mut state);
        state.tuning = new_tuning;
        return Ok("Mapped Guitar Grid to JI Ratios!".to_string());
    }

    // --- EDO MODE LOGIC ---
    let edo: f32 = edo_str.parse().map_err(|_| "Invalid EDO")?;
    let (new_tuning, _) =
        compute_edo_grid_mapping(edo, ref_pitch, open_strings, horiz_steps, capo, octave)?;

    let mut state = state_mutex.lock().unwrap();
    disable_sweetener(&mut state);
    state.tuning = new_tuning;
    Ok(format!("Mapped Guitar Grid to {} EDO!", edo))
}

pub fn apply_custom_tuning(state_mutex: Arc<Mutex<MidiState>>, multipliers: &[f32], kbm: &Kbm) -> Result<(), String> {
    let n = (multipliers.len() - 1) as i32; 
    let period = multipliers[n as usize];   
    let calc_ratio = |degree: i32| -> f32 { period.powi(degree.div_euclid(n)) * multipliers[degree.rem_euclid(n) as usize] };

    let ref_degree = if kbm.map_size == 0 { kbm.ref_note - kbm.middle_note } else {
        let diff = kbm.ref_note - kbm.middle_note;
        let index = diff.rem_euclid(kbm.map_size) as usize;
        if let Some(&Some(mapped_val)) = kbm.mapping.get(index) {
            mapped_val + diff.div_euclid(kbm.map_size) * kbm.formal_octave
        } else { return Err("Reference Note maps to 'x'.".to_string()); }
    };

    let base_freq = kbm.ref_freq / calc_ratio(ref_degree); 
    let mut new_tuning = [0.0; 128]; 
    
    for i in 0..128 {
        if i < kbm.first_note || i > kbm.last_note { continue; }
        let degree = if kbm.map_size == 0 { i - kbm.middle_note } else {
            let diff = i - kbm.middle_note;
            match kbm.mapping.get(diff.rem_euclid(kbm.map_size) as usize) {
                Some(&Some(mapped_val)) => mapped_val + diff.div_euclid(kbm.map_size) * kbm.formal_octave,
                _ => continue, 
            }
        };
        new_tuning[i as usize] = base_freq * calc_ratio(degree);
    }
    
    let mut state = state_mutex.lock().unwrap();
    disable_sweetener(&mut state);
    state.tuning = new_tuning;
    Ok(())
}

pub fn parse_scl_content(lines: &[String]) -> Result<Vec<f32>, String> {
    let mut it = lines.iter().filter(|l| !l.trim().starts_with('!'));
    let _ = it.next().ok_or("Missing SCL description")?;
    let mut nn_line = it.next().ok_or("Missing SCL note count")?.trim();
    while nn_line.is_empty() { nn_line = it.next().ok_or("Missing SCL note count")?.trim(); }
    let num_notes: usize = nn_line.parse().map_err(|_| "Invalid SCL note count")?;
    
    if num_notes == 0 { return Err("0-note unsupported.".into()); }
    let mut multipliers = Vec::with_capacity(num_notes + 1);
    multipliers.push(1.0);

    for line in it {
        if multipliers.len() > num_notes { break; }
        let trimmed = line.trim();
        if trimmed.is_empty() { continue; } 
        let token = trimmed.split_whitespace().next().unwrap_or("");
        
        let multiplier = parse_interval(token)?;
        if multiplier <= 0.0 { return Err("Multiplier must be positive".into()); }
        
        multipliers.push(multiplier);
    }
    Ok(multipliers)
}

pub fn parse_kbm_content(lines: &[String]) -> Result<Kbm, String> {
    let mut it = lines.iter().filter(|l| !l.trim().starts_with('!'));
    let mut next_val = || -> Result<&str, String> { 
        loop { 
            let l = it.next().ok_or("Incomplete KBM data")?.trim(); 
            if !l.is_empty() { return Ok(l); } 
        } 
    };

    let map_size: i32 = next_val()?.parse().map_err(|_| "Invalid map size")?;
    let first_note: i32 = next_val()?.parse().map_err(|_| "Invalid first note")?;
    let last_note: i32 = next_val()?.parse().map_err(|_| "Invalid last note")?;
    let middle_note: i32 = next_val()?.parse().map_err(|_| "Invalid middle note")?;
    let ref_note: i32 = next_val()?.parse().map_err(|_| "Invalid reference note")?;
    let ref_freq: f32 = next_val()?.parse().map_err(|_| "Invalid reference frequency")?;
    let formal_octave: i32 = next_val()?.parse().map_err(|_| "Invalid formal octave")?;

    let mut mapping = Vec::new();
    if map_size > 0 {
        for _ in 0..map_size {
            if let Ok(l) = next_val() {
                let val = l.split_whitespace().next().unwrap_or("x");
                if val.eq_ignore_ascii_case("x") { mapping.push(None); } 
                else { mapping.push(Some(val.parse().map_err(|_| "Invalid map step")?)); }
            } else { break; }
        }
    }
    Ok(Kbm { map_size, first_note, last_note, middle_note, ref_note, ref_freq, formal_octave, mapping })
}

pub fn sync_notepad_tuning(state_mutex: Arc<Mutex<MidiState>>, scl_lines: &[String], kbm_lines: &[String]) -> Result<String, String> {
    let multipliers = parse_scl_content(scl_lines)?;
    let kbm = parse_kbm_content(kbm_lines).unwrap_or(Kbm { 
        map_size: 0, first_note: 0, last_note: 127, middle_note: 69, 
        ref_note: 69, ref_freq: 440.0, formal_octave: (multipliers.len() - 1) as i32, 
        mapping: vec![] 
    });
    apply_custom_tuning(state_mutex, &multipliers, &kbm)?;
    Ok(format!("Notepad tuned successfully ({} notes).", multipliers.len() - 1))
}

pub fn update_tuning(state_mutex: Arc<Mutex<MidiState>>, choice: &str) -> bool {
    let choice_char = choice.chars().next().unwrap_or(' ');
    let mut state = state_mutex.lock().unwrap();
    let pitch_ref = state.synth_ref_note as f32;
    let pitch_center = state.synth_pitch_center;

    match choice_char {
        '1' => { for i in 0..128 { state.tuning[i] = pitch_center * 2.0f32.powf((i as f32 - pitch_ref) / 12.0); } }
        '2' => { for i in 0..128 { state.tuning[i] = pitch_center * 2.0f32.powf((i as f32 - pitch_ref) / 24.0); } }
        '3' => { 
            let ratios = [1.0, 17.0/16.0, 9.0/8.0, 6.0/5.0, 5.0/4.0, 4.0/3.0, 11.0/8.0, 3.0/2.0, 13.0/8.0, 5.0/3.0, 7.0/4.0, 15.0/8.0];
            let base_c_freq = pitch_center * (3.0 / 5.0); 
            for i in 0..128 { state.tuning[i] = base_c_freq * ratios[i % 12] * 2.0f32.powi((i / 12) as i32 - 5); }
        }
        '4'..='9' => { 
            let n = match choice_char { '4'=>17, '5'=>19, '6'=>22, '7'=>31, '8'=>41, '9'=>53, _=>12 };
            for i in 0..128 { state.tuning[i] = pitch_center * 2.0f32.powf((i as f32 - pitch_ref) / n as f32); }
        }
        _ => return false,
    }
    disable_sweetener(&mut state);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backwards_compatible_presets_yml_deserialization() {
        let legacy_yaml = r#"
preset1:
  input_device: ""
  output_device: ""
  output_type: Multi-timbral
  pb_range: 12
  channels_out: [1, 2, 3, 4]
  active: equal_division
  equal_division:
    divisions: "12"
    interval_to_divide: 2/1
  guitar_grid:
    is_ji: false
    edo: "41"
    ref_midi: "48"
    ref_hz: "260.89"
    horiz_step: "2"
    capo: "0"
    octave: "0"
    unequal_frets_on: false
    unequal_frets: ["2"]
    open_strings: ["0", "0", "0", "0", "0", "0", "0", "0"]
  file:
    scl: ""
    kbm: ""
"#;
        let legacy: PresetsConfig =
            serde_saphyr::from_str(legacy_yaml).expect("legacy YAML without sweetened_41 should deserialize");
        assert!(legacy["preset1"].sweetened_41.is_none());

        // Also verify legacy input_mode aliases deserialize cleanly into the new Grid Map modes
        let alias_yaml = r#"
preset2:
  input_device: ""
  output_device: ""
  output_type: MPE
  pb_range: 48
  channels_out: [1, 2]
  active: sweetened_41
  equal_division:
    divisions: "12"
    interval_to_divide: 2/1
  guitar_grid:
    is_ji: false
    edo: "41"
    ref_midi: "48"
    ref_hz: "260.89"
    horiz_step: "2"
    capo: "0"
    octave: "0"
    unequal_frets_on: false
    unequal_frets: ["2"]
    open_strings: ["0", "0", "0", "0", "0", "0", "0", "0"]
  file:
    scl: ""
    kbm: ""
  sweetened_41:
    input_mode: KiteGuitar
"#;
        let aliased: PresetsConfig =
            serde_saphyr::from_str(alias_yaml).expect("legacy input_mode alias should deserialize");
        assert_eq!(
            aliased["preset2"].sweetened_41.as_ref().unwrap().input_mode,
            EdostepInputMode::VMaj3rdsKite
        );
    }

    #[test]
    fn sweetened_41_preset_round_trip() {
        let mut cfg = PresetsConfig::new();
        let p = Preset {
            active: "sweetened_41".to_string(),
            sweetened_41: Some(PresetSweetened41 {
                strength: 0.75,
                centering: CenteringMethod::ZeroSum,
                scaling: SweetenScaling::Linear,
                temper_meantone: false,
                odd_limit: 19,
                lookback_ms: 150,
                input_mode: EdostepInputMode::VMaj3rdsKite,
                ref_midi: 60,
                ref_hz: 261.62558,
                input_device_2: "Launchpad 2".to_string(),
                input_device_3: "Launchpad 3".to_string(),
                horz_offset_2: 9,
                horz_offset_3: -9,
            }),
            ..Preset::default()
        };
        cfg.insert("preset9".to_string(), p);

        let yaml = serde_saphyr::to_string(&cfg).expect("serialize preset");
        let decoded: PresetsConfig = serde_saphyr::from_str(&yaml).expect("deserialize preset");
        let s41 = decoded["preset9"].sweetened_41.as_ref().unwrap();
        assert_eq!(s41.centering, CenteringMethod::ZeroSum);
        assert_eq!(s41.scaling, SweetenScaling::Linear);
        assert_eq!(s41.input_mode, EdostepInputMode::VMaj3rdsKite);
        assert!(!s41.temper_meantone);
        assert_eq!(s41.lookback_ms, 150);
        assert_eq!(s41.input_device_2, "Launchpad 2");
        assert_eq!(s41.input_device_3, "Launchpad 3");
        assert_eq!(s41.horz_offset_2, 9);
        assert_eq!(s41.horz_offset_3, -9);
    }

    #[test]
    fn switching_away_disables_sweetener() {
        let state = Arc::new(Mutex::new(MidiState::default()));
        apply_sweetened_41_tuning(state.clone(), SweetenerConfig::default(), [9, 18]).unwrap();
        assert!(state.lock().unwrap().sweetener_enabled);

        apply_equal_division(state.clone(), "12", "2/1").unwrap();
        assert!(!state.lock().unwrap().sweetener_enabled);

        apply_sweetened_41_tuning(state.clone(), SweetenerConfig::default(), [9, 18]).unwrap();
        let open = [
            "1/1".to_string(),
            "1/1".to_string(),
            "1/1".to_string(),
            "1/1".to_string(),
            "1/1".to_string(),
            "1/1".to_string(),
            "1/1".to_string(),
            "1/1".to_string(),
        ];
        apply_grid_tuning(
            state.clone(),
            true,
            false,
            "41",
            "440",
            &open,
            &["5/4".to_string()],
            "0",
            "0",
        )
        .unwrap();
        assert!(!state.lock().unwrap().sweetener_enabled);

        apply_sweetened_41_tuning(state.clone(), SweetenerConfig::default(), [9, 18]).unwrap();
        let open_edo: [String; 8] = std::array::from_fn(|_| "0".to_string());
        apply_grid_tuning(
            state.clone(),
            false,
            false,
            "41",
            "440",
            &open_edo,
            &["2".to_string()],
            "0",
            "0",
        )
        .unwrap();
        assert!(!state.lock().unwrap().sweetener_enabled);

        apply_sweetened_41_tuning(state.clone(), SweetenerConfig::default(), [9, 18]).unwrap();
        let kbm = Kbm {
            map_size: 0,
            first_note: 0,
            last_note: 127,
            middle_note: 69,
            ref_note: 69,
            ref_freq: 440.0,
            formal_octave: 12,
            mapping: vec![],
        };
        apply_custom_tuning(state.clone(), &[1.0, 2.0], &kbm).unwrap();
        assert!(!state.lock().unwrap().sweetener_enabled);

        apply_sweetened_41_tuning(state.clone(), SweetenerConfig::default(), [9, 18]).unwrap();
        assert!(update_tuning(state.clone(), "1"));
        assert!(!state.lock().unwrap().sweetener_enabled);
    }

    #[test]
    fn sweetened_41_guitar_grid_maps_edosteps_and_keeps_sweetener_on() {
        let state = Arc::new(Mutex::new(MidiState::default()));
        let open = [
            "13".to_string(),
            "0".to_string(),
            "-17".to_string(),
            "-28".to_string(),
            "-41".to_string(),
            "-52".to_string(),
            "-65".to_string(),
            "-82".to_string(),
        ];
        apply_sweetened_41_grid_tuning(
            state.clone(),
            SweetenerConfig::default(),
            "260.89",
            &open,
            &["2".to_string()],
            "1",
            "0",
            [9, 18],
        )
        .unwrap();

        let s = state.lock().unwrap();
        assert!(s.sweetener_enabled);
        assert_eq!(s.sweetener_config.input_mode, EdostepInputMode::GuitarGrid);
        // Input 1: Row 0, Col 0 -> midi 0: open 13 + capo(1)*2 = 15
        assert_eq!(s.note_to_edostep[0], Some(15));
        // Input 1: Row 1, Col 0 -> midi 16: open 0 + capo(1)*2 = 2
        assert_eq!(s.note_to_edostep[16], Some(2));
        // Input 1: Row 1, Col 2 -> midi 18: open 0 + (2+1)*2 = 6
        assert_eq!(s.note_to_edostep[18], Some(6));
        // Input 2 (Horz Offset +9): Row 1, Col 0 -> midi 16: open 0 + (0+1+9)*2 = 20
        assert_eq!(s.extra_note_to_edostep[0][16], Some(20));
        // Input 3 (Horz Offset +18): Row 1, Col 0 -> midi 16: open 0 + (0+1+18)*2 = 38
        assert_eq!(s.extra_note_to_edostep[1][16], Some(38));
        let expected_hz = 260.89_f32 * 2.0_f32.powf(15.0 / 41.0);
        assert!((s.tuning[0] - expected_hz).abs() < 1e-3);
        let expected_hz_2 = 260.89_f32 * 2.0_f32.powf(20.0 / 41.0);
        assert!((s.extra_tunings[0][16] - expected_hz_2).abs() < 1e-3);
    }

    #[test]
    fn grid_map_presets_match_context_presets() {
        let state = Arc::new(Mutex::new(MidiState::default()));

        // QtrFifths (preset1): open [4,3,2,1,0,-1,-2,-3], horiz 6, capo 4
        let cfg1 = SweetenerConfig {
            input_mode: EdostepInputMode::QtrFifths,
            ..SweetenerConfig::default()
        };
        apply_sweetened_41_tuning(state.clone(), cfg1, [9, 18]).unwrap();
        {
            let s = state.lock().unwrap();
            // Row 0, Col 0 (midi 0): 4 + 4*6 = 28
            assert_eq!(s.note_to_edostep[0], Some(28));
            // Row 4, Col 0 (midi 64): 0 + 4*6 = 24
            assert_eq!(s.note_to_edostep[64], Some(24));
            // Input 2 (capo 4+9=13): Row 4, Col 0 -> 0 + 13*6 = 78
            assert_eq!(s.extra_note_to_edostep[0][64], Some(78));
        }

        // vMaj3rdsKite (preset2): open [13,0,-13,-26,-39,-52,-65,-78], horiz 2, capo 0
        let cfg2 = SweetenerConfig {
            input_mode: EdostepInputMode::VMaj3rdsKite,
            ..SweetenerConfig::default()
        };
        apply_sweetened_41_tuning(state.clone(), cfg2, [9, 18]).unwrap();
        {
            let s = state.lock().unwrap();
            assert_eq!(s.note_to_edostep[0], Some(13));
            assert_eq!(s.note_to_edostep[16], Some(0));
            assert_eq!(s.note_to_edostep[32], Some(-13));
            // Input 2 (capo +9): Row 1, Col 0 -> 0 + 9*2 = 18
            assert_eq!(s.extra_note_to_edostep[0][16], Some(18));
        }

        // 4thsFull41 (preset3): open [53,36,19,2,-15,-32,-49,-66], horiz 1, capo 0
        let cfg3 = SweetenerConfig {
            input_mode: EdostepInputMode::FourthsFull41,
            ..SweetenerConfig::default()
        };
        apply_sweetened_41_tuning(state.clone(), cfg3, [9, 18]).unwrap();
        {
            let s = state.lock().unwrap();
            assert_eq!(s.note_to_edostep[0], Some(53));
            assert_eq!(s.note_to_edostep[1], Some(54));
            assert_eq!(s.note_to_edostep[16], Some(36));
            // Input 3 (capo +18): Row 3 (open 2), Col 0 -> 2 + 18*1 = 20
            assert_eq!(s.extra_note_to_edostep[1][48], Some(20));
        }
    }
}