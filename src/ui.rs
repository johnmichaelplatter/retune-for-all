use std::time::Duration;
use std::sync::{Arc, Mutex};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Style, Modifier},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Wrap, Tabs},
    Terminal, Frame,
};
use ratatui_textarea::TextArea;
use tui_menu::{Menu, MenuItem, MenuState, MenuEvent};

use crate::arp::{
    ArpConfig, ArpDivision, ArpMode, ArpTimingMode, MAX_BPM, MAX_OCTAVES, MAX_RATE_MS, MIN_BPM,
    MIN_RATE_MS,
};
use crate::midi::{
    MidiState, rebend_active_voices, recompute_sweetening, send_mpe_configuration, set_arp_config,
    set_latch_enabled, toggle_sweetener_latch,
};
use crate::sweetener::{
    CenteringMethod, EdostepInputMode, MAX_ODD_LIMIT, MIN_ODD_LIMIT, SweetenScaling,
    SweetenerConfig, SweetenerTables, sanitize_odd_limit,
};
use crate::tuning::{
    DEFAULT_HORZ_OFFSET_2, DEFAULT_HORZ_OFFSET_3, Preset, PresetSweetened41, PresetsConfig,
    apply_equal_division, apply_grid_tuning, apply_sweetened_41_grid_tuning,
    apply_sweetened_41_tuning, prompt_input, update_tuning,
};

#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    SelectInput(usize),
    SelectInput2(Option<usize>),
    SelectInput3(Option<usize>),
    SelectOutput(usize),
}

#[derive(PartialEq, Clone, Copy)]
pub enum Focus {
    Input, Output, Mode, PitchBend, Channel(usize),
    Divisions, Interval,
    GridModeToggle, GridEdo, GridRefPitch, GridHoriz, GridCapo, GridOctave,
    GridUnequalToggle, GridUnequal(usize), GridOpen(usize),
    SweetenToggle, SweetenStrength, SweetenCentering, SweetenScaling,
    SweetenMeantone, SweetenOddLimit, SweetenInputMode, SweetenLookbackMs,
    SweetenInput2, SweetenHorzOffset2, SweetenInput3, SweetenHorzOffset3,
    ArpToggle, ArpTimingToggle, ArpRateValue, ArpDivision, ArpTriplet, ArpDotted,
    ArpMode, ArpOctave,
    LatchToggle,
    CommandInput, Notepad,
}

pub struct UiState {
    pub focus: Focus,
    pub is_menu_active: bool,
    pub menu_state: MenuState<MenuAction>,
    pub is_editing_pb: bool,
    pub clear_pb: bool,
    pub pb_input: String,

    pub is_editing_divisions: bool,
    pub clear_divisions: bool,
    pub divisions_input: String,

    pub is_editing_interval: bool,
    pub clear_interval: bool,
    pub interval_input: String,

    pub grid_is_ji: bool, // NEW: Tracks EDO vs JI Mode
    pub grid_edo: String,
    pub grid_ref_pitch: String,
    pub grid_horiz: String,
    pub grid_capo: String,
    pub grid_octave: String,
    pub grid_open: [String; 8],
    pub grid_unequal: [String; 9],
    pub grid_unequal_toggle: bool,
    pub is_editing_grid: bool,
    pub clear_grid: bool,

    pub in_ports: Vec<String>,
    pub out_ports: Vec<String>,
    pub selected_in: usize,
    pub selected_in_2: Option<usize>,
    pub selected_in_3: Option<usize>,
    pub selected_out: usize,
    pub input: String,
    pub logs: Vec<String>,

    pub active_file_tab: usize,
    pub is_typing_in_notepad: bool,
    pub scl_textarea: ratatui_textarea::TextArea<'static>,
    pub kbm_textarea: ratatui_textarea::TextArea<'static>,

    pub presets: PresetsConfig,
    pub pending_action: Option<char>, 
    pub active_tuning_mode: String,
    pub pre_sweeten_mode: String,

    pub sweeten_strength: u8,
    pub is_editing_sweeten_strength: bool,
    pub sweeten_centering: CenteringMethod,
    pub sweeten_scaling: SweetenScaling,
    pub sweeten_meantone: bool,
    pub sweeten_input_mode: EdostepInputMode,
    pub sweeten_lookback_input: String,
    pub is_editing_sweeten_lookback: bool,
    pub clear_sweeten_lookback: bool,
    pub sweeten_odd_limit: u8,
    pub is_editing_sweeten_odd_limit: bool,
    pub sweeten_horz_offset_2: String,
    pub is_editing_sweeten_offset_2: bool,
    pub clear_sweeten_offset_2: bool,
    pub sweeten_horz_offset_3: String,
    pub is_editing_sweeten_offset_3: bool,
    pub clear_sweeten_offset_3: bool,
    pub sweeten_ref_midi: u8,
    pub sweeten_ref_hz: f32,

    pub arp_enabled: bool,
    pub arp_timing_mode: ArpTimingMode,
    pub arp_bpm_input: String,
    pub arp_ms_input: String,
    pub is_editing_arp_rate: bool,
    pub clear_arp_rate: bool,
    pub arp_division: ArpDivision,
    pub is_editing_arp_division: bool,
    pub arp_triplet: bool,
    pub arp_dotted: bool,
    pub arp_mode: ArpMode,
    pub is_editing_arp_mode: bool,
    pub arp_octave_input: String,
    pub is_editing_arp_octave: bool,
    pub clear_arp_octave: bool,

    pub latch_enabled: bool,
}

impl Default for UiState {
    fn default() -> Self {
        let mut scl = TextArea::default();
        scl.set_block(Block::default().borders(Borders::TOP));
        scl.insert_str("!\n12 EDO\n12\n!\n100.0\n200.0\n300.0\n400.0\n500.0\n600.0\n700.0\n800.0\n900.0\n1000.0\n1100.0\n2/1\n"); 
        
        let mut kbm = TextArea::default();
        kbm.set_block(Block::default().borders(Borders::TOP));
        kbm.insert_str("! Default KBM\n!Number of Notes\n0\n!Bottom Note\n0\n!Top Note\n127 \n!MIDI note for mapping\n69 \n!MIDI note for Tuning\n69 \n!Tuning Frequency\n440.0 \n!Formal Octave:\n12 \n!Mapping list:");
        


        Self {
            focus: Focus::CommandInput,
            
            is_menu_active: false,
            menu_state: MenuState::new(vec![]),

            is_editing_pb: false,
            clear_pb: false,
            pb_input: String::new(),

            is_editing_divisions: false,
            clear_divisions: false,
            divisions_input: "12".to_string(),

            is_editing_interval: false,
            clear_interval: false,
            interval_input: "2/1".to_string(),

            grid_is_ji: false,
            grid_edo: "41".to_string(),
            grid_ref_pitch: "260.89".to_string(),
            grid_horiz: "2".to_string(),
            grid_capo: "0".to_string(),
            grid_octave: "0".to_string(),
            grid_open: ["13".to_string(), "0".to_string(), "-17".to_string(), "-28".to_string(), "-41".to_string(), "-52".to_string(), "-65".to_string(), "-82".to_string()],
            grid_unequal: ["2".to_string(), "2".to_string(), "2".to_string(), "2".to_string(), "2".to_string(), "2".to_string(), "2".to_string(), "2".to_string(), "2".to_string()],
            grid_unequal_toggle: false,
            is_editing_grid: false,
            clear_grid: false,

            in_ports: vec![],
            out_ports: vec![],
            selected_in: 0,
            selected_in_2: None,
            selected_in_3: None,
            selected_out: 0,
            input: String::new(),
            logs: vec!["Welcome to Retune for All!".into(), "Navigate to Settings with Arrow Keys to Configure.".into()],            
            active_file_tab: 0,
            is_typing_in_notepad: false,
            scl_textarea: scl,
            kbm_textarea: kbm,

            presets: crate::tuning::load_presets_from_file(),
            pending_action: None,
            active_tuning_mode: "equal_division".to_string(),
            pre_sweeten_mode: "equal_division".to_string(),

            sweeten_strength: 100,
            is_editing_sweeten_strength: false,
            sweeten_centering: CenteringMethod::MinMax,
            sweeten_scaling: SweetenScaling::Clamp,
            sweeten_meantone: true,
            sweeten_input_mode: EdostepInputMode::QtrFifths,
            sweeten_lookback_input: "100".to_string(),
            is_editing_sweeten_lookback: false,
            clear_sweeten_lookback: false,
            sweeten_odd_limit: 21,
            is_editing_sweeten_odd_limit: false,
            sweeten_horz_offset_2: DEFAULT_HORZ_OFFSET_2.to_string(),
            is_editing_sweeten_offset_2: false,
            clear_sweeten_offset_2: false,
            sweeten_horz_offset_3: DEFAULT_HORZ_OFFSET_3.to_string(),
            is_editing_sweeten_offset_3: false,
            clear_sweeten_offset_3: false,
            sweeten_ref_midi: 69,
            sweeten_ref_hz: 440.0,

            arp_enabled: false,
            arp_timing_mode: ArpTimingMode::Tempo,
            arp_bpm_input: "120".to_string(),
            arp_ms_input: "250".to_string(),
            is_editing_arp_rate: false,
            clear_arp_rate: false,
            arp_division: ArpDivision::Eighth,
            is_editing_arp_division: false,
            arp_triplet: false,
            arp_dotted: false,
            arp_mode: ArpMode::Up,
            is_editing_arp_mode: false,
            arp_octave_input: "0".to_string(),
            is_editing_arp_octave: false,
            clear_arp_octave: false,

            latch_enabled: false,
        }
    }
}

impl UiState {
    pub fn is_sweeten_active(&self) -> bool {
        self.active_tuning_mode == "sweetened_41"
    }

    pub fn build_arp_config(&self) -> ArpConfig {
        let bpm = self
            .arp_bpm_input
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_BPM, MAX_BPM))
            .unwrap_or(120.0);
        let rate_ms = self
            .arp_ms_input
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v.clamp(MIN_RATE_MS, MAX_RATE_MS))
            .unwrap_or(250.0);
        let octaves = self
            .arp_octave_input
            .trim()
            .parse::<u8>()
            .map(|v| v.min(MAX_OCTAVES))
            .unwrap_or(0);
        ArpConfig {
            enabled: self.arp_enabled,
            timing_mode: self.arp_timing_mode,
            bpm,
            division: self.arp_division,
            triplet: self.arp_triplet,
            dotted: self.arp_dotted,
            rate_ms,
            mode: self.arp_mode,
            octaves,
        }
    }

    fn apply_arp_change(&mut self, state_mutex: Arc<Mutex<MidiState>>) {
        let cfg = self.build_arp_config();
        let mut s = state_mutex.lock().unwrap();
        set_arp_config(&mut s, cfg);
    }

    pub fn build_sweetener_config(&self) -> SweetenerConfig {
        SweetenerConfig {
            strength: (self.sweeten_strength.min(100) as f32) / 100.0,
            centering: self.sweeten_centering,
            scaling: self.sweeten_scaling,
            temper_meantone: self.sweeten_meantone,
            odd_limit: sanitize_odd_limit(self.sweeten_odd_limit),
            lookback_ms: self.sweeten_lookback_input.parse::<u64>().unwrap_or(100),
            input_mode: self.sweeten_input_mode,
            ref_midi: self.sweeten_ref_midi,
            ref_hz: self.sweeten_ref_hz,
        }
    }

    pub fn extra_horz_offsets(&self) -> [i32; 2] {
        [
            self.sweeten_horz_offset_2
                .trim()
                .parse::<i32>()
                .unwrap_or(DEFAULT_HORZ_OFFSET_2),
            self.sweeten_horz_offset_3
                .trim()
                .parse::<i32>()
                .unwrap_or(DEFAULT_HORZ_OFFSET_3),
        ]
    }

    fn reset_grid_to_default_41edo(&mut self) {
        self.grid_is_ji = false;
        self.grid_edo = "41".to_string();
        self.grid_ref_pitch = "260.89".to_string();
        self.grid_horiz = "2".to_string();
        self.grid_capo = "0".to_string();
        self.grid_octave = "0".to_string();
        self.grid_open = [
            "13".to_string(),
            "0".to_string(),
            "-17".to_string(),
            "-28".to_string(),
            "-41".to_string(),
            "-52".to_string(),
            "-65".to_string(),
            "-82".to_string(),
        ];
        self.grid_unequal = std::array::from_fn(|_| "2".to_string());
        self.grid_unequal_toggle = false;
    }

    fn apply_current_grid(&mut self, state_mutex: Arc<Mutex<MidiState>>) {
        if self.is_sweeten_active() {
            if self.grid_is_ji || self.grid_edo.trim() != "41" {
                self.reset_grid_to_default_41edo();
                self.logs.push("Reverted Guitar Grid to default 41-EDO template for Sweetkeys.".to_string());
            }
            let horiz = if self.grid_unequal_toggle {
                self.grid_unequal.to_vec()
            } else {
                vec![self.grid_horiz.clone()]
            };
            self.sweeten_input_mode = EdostepInputMode::GuitarGrid;
            let cfg = self.build_sweetener_config();
            let offsets = self.extra_horz_offsets();
            match apply_sweetened_41_grid_tuning(
                state_mutex.clone(),
                cfg.clone(),
                &self.grid_ref_pitch,
                &self.grid_open,
                &horiz,
                &self.grid_capo,
                &self.grid_octave,
                offsets,
            ) {
                Ok(msg) => self.logs.push(msg),
                Err(_) => {
                    self.reset_grid_to_default_41edo();
                    let default_horiz = vec![self.grid_horiz.clone()];
                    match apply_sweetened_41_grid_tuning(
                        state_mutex,
                        cfg,
                        &self.grid_ref_pitch,
                        &self.grid_open,
                        &default_horiz,
                        &self.grid_capo,
                        &self.grid_octave,
                        offsets,
                    ) {
                        Ok(msg) => self.logs.push(format!("Reverted to default 41-EDO grid. {}", msg)),
                        Err(e) => self.logs.push(format!("Grid Error: {}", e)),
                    }
                }
            }
        } else {
            let horiz = if self.grid_unequal_toggle {
                self.grid_unequal.to_vec()
            } else {
                vec![self.grid_horiz.clone()]
            };
            self.active_tuning_mode = "guitar_grid".to_string();
            match apply_grid_tuning(
                state_mutex,
                self.grid_is_ji,
                self.grid_unequal_toggle,
                &self.grid_edo,
                &self.grid_ref_pitch,
                &self.grid_open,
                &horiz,
                &self.grid_capo,
                &self.grid_octave,
            ) {
                Ok(msg) => self.logs.push(msg),
                Err(e) => self.logs.push(format!("Grid Error: {}", e)),
            }
        }
    }

    fn apply_sweetener_change(
        &mut self,
        state_mutex: Arc<Mutex<MidiState>>,
        reset_mapping: bool,
        activate_if_off: bool,
    ) {
        if !self.is_sweeten_active() && !activate_if_off {
            return;
        }
        if self.is_sweeten_active() && !reset_mapping {
            let cfg = self.build_sweetener_config();
            let mut s = state_mutex.lock().unwrap();
            let target_odd = sanitize_odd_limit(cfg.odd_limit);
            if s.sweetener_tables.odd_limit() != target_odd {
                s.sweetener_tables = SweetenerTables::new(target_odd);
            }
            s.sweetener_config = cfg;
            recompute_sweetening(&mut s);
            rebend_active_voices(&mut s);
            return;
        }
        if !self.is_sweeten_active() {
            self.pre_sweeten_mode = self.active_tuning_mode.clone();
            if self.pre_sweeten_mode == "guitar_grid" {
                self.sweeten_input_mode = EdostepInputMode::GuitarGrid;
            }
        }
        self.active_tuning_mode = "sweetened_41".to_string();
        if self.sweeten_input_mode == EdostepInputMode::GuitarGrid {
            self.apply_current_grid(state_mutex);
        } else {
            let cfg = self.build_sweetener_config();
            let offsets = self.extra_horz_offsets();
            match apply_sweetened_41_tuning(state_mutex, cfg, offsets) {
                Ok(msg) => self.logs.push(msg),
                Err(e) => self.logs.push(format!("Sweetkeys (41 EDO) Error: {}", e)),
            }
        }
    }

    pub fn load_preset(&mut self, state_mutex: Arc<Mutex<MidiState>>, preset_key: &str) -> Option<UiAction> {
        if let Some(preset) = self.presets.get(preset_key).cloned() {
            self.pb_input = preset.pb_range.to_string();
            self.divisions_input = preset.equal_division.divisions.clone();
            self.interval_input = preset.equal_division.interval_to_divide.clone();
            
            self.grid_is_ji = preset.guitar_grid.is_ji;
            self.grid_edo = preset.guitar_grid.edo.clone();
            self.grid_ref_pitch = preset.guitar_grid.ref_hz.clone();
            self.grid_horiz = preset.guitar_grid.horiz_step.clone();
            self.grid_capo = preset.guitar_grid.capo.clone();
            self.grid_octave = preset.guitar_grid.octave.clone();
            self.grid_unequal_toggle = preset.guitar_grid.unequal_frets_on;
            
            for (i, val) in preset.guitar_grid.unequal_frets.iter().enumerate().take(9) { self.grid_unequal[i] = val.clone(); }
            for (i, val) in preset.guitar_grid.open_strings.iter().enumerate().take(8) { self.grid_open[i] = val.clone(); }
            
            self.scl_textarea = TextArea::new(preset.file.scl.lines().map(|s| s.to_string()).collect());
            self.kbm_textarea = TextArea::new(preset.file.kbm.lines().map(|s| s.to_string()).collect());

            let mut conn_changed = false;

            if let Some(ref s41) = preset.sweetened_41 {
                self.sweeten_strength = (s41.strength.clamp(0.0, 1.0) * 100.0).round() as u8;
                self.sweeten_centering = s41.centering;
                self.sweeten_scaling = s41.scaling;
                self.sweeten_meantone = s41.temper_meantone;
                self.sweeten_input_mode = s41.input_mode;
                self.sweeten_lookback_input = s41.lookback_ms.to_string();
                self.sweeten_odd_limit = sanitize_odd_limit(s41.odd_limit);
                self.sweeten_ref_midi = s41.ref_midi;
                self.sweeten_ref_hz = s41.ref_hz;
                self.sweeten_horz_offset_2 = s41.horz_offset_2.to_string();
                self.sweeten_horz_offset_3 = s41.horz_offset_3.to_string();

                let new_in_2 = if s41.input_device_2.is_empty() {
                    None
                } else {
                    self.in_ports.iter().position(|p| p.contains(&s41.input_device_2))
                };
                if self.selected_in_2 != new_in_2 {
                    self.selected_in_2 = new_in_2;
                    conn_changed = true;
                }
                let new_in_3 = if s41.input_device_3.is_empty() {
                    None
                } else {
                    self.in_ports.iter().position(|p| p.contains(&s41.input_device_3))
                };
                if self.selected_in_3 != new_in_3 {
                    self.selected_in_3 = new_in_3;
                    conn_changed = true;
                }
            }

            if !preset.input_device.is_empty()
                && let Some(idx) = self.in_ports.iter().position(|p| p.contains(&preset.input_device))
                && self.selected_in != idx
            {
                self.selected_in = idx;
                conn_changed = true;
            }
            if !preset.output_device.is_empty()
                && let Some(idx) = self.out_ports.iter().position(|p| p.contains(&preset.output_device))
                && self.selected_out != idx
            {
                self.selected_out = idx;
                conn_changed = true;
            }

            if let Some(ref arp) = preset.arp {
                self.arp_enabled = arp.enabled;
                self.arp_timing_mode = arp.timing_mode;
                self.arp_bpm_input = format_compact_float(arp.bpm.clamp(MIN_BPM, MAX_BPM));
                self.arp_ms_input = format_compact_float(arp.rate_ms.clamp(MIN_RATE_MS, MAX_RATE_MS));
                self.arp_division = arp.division;
                self.arp_triplet = arp.triplet;
                self.arp_dotted = arp.dotted;
                self.arp_mode = arp.mode;
                self.arp_octave_input = arp.octaves.min(MAX_OCTAVES).to_string();
            }

            let mut s = state_mutex.lock().unwrap();
            s.pitch_bend_range = preset.pb_range;
            s.is_mpe = preset.output_type.to_lowercase().contains("mpe");
            for i in 0..16 { s.channel_enabled[i] = preset.channels_out.contains(&(i + 1)); }
            if preset.arp.is_some() {
                set_arp_config(&mut s, self.build_arp_config());
            }
            drop(s);
            
            self.active_tuning_mode = preset.active.clone();
            match preset.active.as_str() {
                "equal_division" => { let _ = apply_equal_division(state_mutex.clone(), &self.divisions_input, &self.interval_input); }
                "guitar_grid" => {
                    let horiz = if self.grid_unequal_toggle { self.grid_unequal.to_vec() } else { vec![self.grid_horiz.clone()] };
                    let _ = apply_grid_tuning(state_mutex.clone(), self.grid_is_ji, self.grid_unequal_toggle, &self.grid_edo, &self.grid_ref_pitch, &self.grid_open, &horiz, &self.grid_capo, &self.grid_octave);
                }
                "file" => { let _ = crate::tuning::sync_notepad_tuning(state_mutex.clone(), self.scl_textarea.lines(), self.kbm_textarea.lines()); }
                "sweetened_41" => {
                    let offsets = self.extra_horz_offsets();
                    if self.sweeten_input_mode == EdostepInputMode::GuitarGrid {
                        let horiz = if self.grid_unequal_toggle { self.grid_unequal.to_vec() } else { vec![self.grid_horiz.clone()] };
                        let _ = apply_sweetened_41_grid_tuning(state_mutex.clone(), self.build_sweetener_config(), &self.grid_ref_pitch, &self.grid_open, &horiz, &self.grid_capo, &self.grid_octave, offsets);
                    } else {
                        let _ = apply_sweetened_41_tuning(state_mutex.clone(), self.build_sweetener_config(), offsets);
                    }
                }
                _ => {}
            }
            self.logs.push(format!("Loaded {}", preset_key));
            
            if conn_changed {
                return Some(UiAction::RefreshConnections);
            }
        } else {
            self.logs.push(format!("{} not found.", preset_key));
        }
        None
    }

    pub fn save_preset(&mut self, state_mutex: Arc<Mutex<MidiState>>, preset_key: &str) {
        let s = state_mutex.lock().unwrap();
        let mut channels_out = Vec::new();
        for i in 0..16 { if s.channel_enabled[i] { channels_out.push(i + 1); } }
        
        let offsets = self.extra_horz_offsets();
        let mut s41_preset = PresetSweetened41::from(self.build_sweetener_config());
        s41_preset.input_device_2 = self
            .selected_in_2
            .and_then(|idx| self.in_ports.get(idx))
            .cloned()
            .unwrap_or_default();
        s41_preset.input_device_3 = self
            .selected_in_3
            .and_then(|idx| self.in_ports.get(idx))
            .cloned()
            .unwrap_or_default();
        s41_preset.horz_offset_2 = offsets[0];
        s41_preset.horz_offset_3 = offsets[1];

        let new_preset = Preset {
            input_device: self.in_ports.get(self.selected_in).cloned().unwrap_or_default(),
            output_device: self.out_ports.get(self.selected_out).cloned().unwrap_or_default(),
            output_type: if s.is_mpe { "MPE".to_string() } else { "Multi-timbral".to_string() },
            pb_range: s.pitch_bend_range,
            channels_out,
            active: self.active_tuning_mode.clone(),
            equal_division: crate::tuning::PresetEqualDivision { divisions: self.divisions_input.clone(), interval_to_divide: self.interval_input.clone() },
            guitar_grid: crate::tuning::PresetGuitarGrid {
                is_ji: self.grid_is_ji,
                edo: self.grid_edo.clone(), ref_hz: self.grid_ref_pitch.clone(), horiz_step: self.grid_horiz.clone(),
                capo: self.grid_capo.clone(), octave: self.grid_octave.clone(), unequal_frets_on: self.grid_unequal_toggle,
                unequal_frets: self.grid_unequal.to_vec(), open_strings: self.grid_open.to_vec(),
            },
            file: crate::tuning::PresetFile { scl: self.scl_textarea.lines().join("\n"), kbm: self.kbm_textarea.lines().join("\n") },
            sweetened_41: Some(s41_preset),
            arp: Some(self.build_arp_config()),
        };
        
        self.presets.insert(preset_key.to_string(), new_preset);
        match crate::tuning::save_presets_to_file(&self.presets) {
            Ok(_) => self.logs.push(format!("Saved {}", preset_key)),
            Err(e) => self.logs.push(format!("Save failed: {}", e)),
        }
    }
}

pub enum UiAction {
    Quit,
    ChangeInput(usize),
    ChangeExtraInput(usize, Option<usize>),
    ChangeOutput(usize),
    RefreshConnections,
}

pub fn render_labeled(text: &str, hotkey_idx: usize) -> Vec<Span<'_>> {
    let (first, rest) = text.split_at(hotkey_idx);
    let (hotkey, last) = rest.split_at(1);
    vec![
        Span::raw(first),
        Span::styled(hotkey, Style::default().add_modifier(Modifier::UNDERLINED)),
        Span::raw(last),
    ]
}

fn format_compact_float(val: f32) -> String {
    if (val - val.round()).abs() < 1e-4 {
        format!("{}", val.round() as i32)
    } else {
        format!("{:.2}", val)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

fn fmt_box<'a>(ui_state: &'a UiState, focus: Focus, val: &'a str) -> Span<'a> {
    let is_focused = ui_state.focus == focus;
    let text = if ui_state.is_editing_grid && is_focused { format!("<{}_>", val) } else { format!("[{}]", val) };
    let style = if is_focused { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    Span::styled(text, style)
}

fn move_focus(current: Focus, direction: &str, ui_state: &UiState) -> Focus {
    let sweeten_locked = ui_state.is_sweeten_active();
    let arp_tempo = ui_state.arp_timing_mode == ArpTimingMode::Tempo;
    match direction {
        "Right" => match current {
            Focus::Input => Focus::Output,
            Focus::Output => Focus::Mode,
            Focus::Mode => Focus::PitchBend,
            Focus::PitchBend => Focus::Channel(0),
            Focus::Channel(i) if i < 15 => Focus::Channel(i + 1),
            Focus::GridUnequal(8) | Focus::GridOctave | Focus::GridRefPitch | Focus::GridUnequalToggle | Focus::Interval => Focus::Notepad,
            Focus::Divisions => Focus::Interval,
            Focus::GridOpen(0) => if sweeten_locked { Focus::GridRefPitch } else { Focus::GridModeToggle },
            Focus::GridModeToggle => if sweeten_locked || ui_state.grid_is_ji { Focus::GridRefPitch } else { Focus::GridEdo },
            Focus::GridEdo => Focus::GridRefPitch,
            Focus::GridHoriz => Focus::GridCapo,
            Focus::GridCapo => Focus::GridOctave,
            Focus::GridUnequal(i) if i < 8 => Focus::GridUnequal(i + 1),
            Focus::GridOpen(1) => if ui_state.grid_unequal_toggle {Focus::GridCapo} else {Focus::GridHoriz},
            Focus::GridOpen(3) => Focus::GridUnequalToggle,
            Focus::GridOpen(4) if ui_state.grid_unequal_toggle => if sweeten_locked { Focus::GridRefPitch } else if ui_state.grid_is_ji { Focus::GridModeToggle } else { Focus::GridEdo },
            Focus::GridOpen(i) if i > 3 => Focus::GridUnequalToggle,
            Focus::SweetenToggle => Focus::SweetenStrength,
            Focus::SweetenStrength => Focus::SweetenCentering,
            Focus::SweetenCentering => Focus::SweetenScaling,
            Focus::SweetenScaling | Focus::SweetenLookbackMs | Focus::SweetenHorzOffset2 | Focus::SweetenHorzOffset3 => Focus::Notepad,
            Focus::SweetenMeantone => Focus::SweetenOddLimit,
            Focus::SweetenOddLimit => Focus::SweetenInputMode,
            Focus::SweetenInputMode => Focus::SweetenLookbackMs,
            Focus::SweetenInput2 => Focus::SweetenHorzOffset2,
            Focus::SweetenInput3 => Focus::SweetenHorzOffset3,
            Focus::ArpToggle => Focus::ArpTimingToggle,
            Focus::ArpTimingToggle => Focus::ArpRateValue,
            Focus::ArpDivision => Focus::ArpTriplet,
            Focus::ArpTriplet => Focus::ArpDotted,
            Focus::ArpMode => Focus::ArpOctave,
            Focus::LatchToggle => Focus::ArpToggle,
            _ => current,
        },
        "Left" => match current {
            Focus::Output => Focus::Input,
            Focus::Mode => Focus::Output,
            Focus::PitchBend => Focus::Mode,
            Focus::Channel(0) => Focus::PitchBend,
            Focus::Channel(i) if i > 0 => Focus::Channel(i - 1),
            Focus::Notepad => Focus::Divisions, 
            Focus::Interval => Focus::Divisions,
            Focus::GridEdo => Focus::GridModeToggle,
            Focus::GridModeToggle => Focus::GridOpen(0),
            Focus::GridRefPitch => if sweeten_locked { Focus::GridOpen(0) } else if ui_state.grid_is_ji { Focus::GridModeToggle } else { Focus::GridEdo },
            Focus::GridHoriz => Focus::GridOpen(1),
            Focus::GridCapo => if ui_state.grid_unequal_toggle {Focus::GridOpen(1)} else {Focus::GridHoriz},
            Focus::GridOctave => Focus::GridCapo,
            Focus::GridUnequal(0) => Focus::GridUnequalToggle,
            Focus::GridUnequal(i) if i > 0 => Focus::GridUnequal(i - 1),
            Focus::GridUnequalToggle => Focus::GridOpen(3),
            Focus::SweetenStrength => Focus::SweetenToggle,
            Focus::SweetenCentering => Focus::SweetenStrength,
            Focus::SweetenScaling => Focus::SweetenCentering,
            Focus::SweetenOddLimit => Focus::SweetenMeantone,
            Focus::SweetenInputMode => Focus::SweetenOddLimit,
            Focus::SweetenLookbackMs => Focus::SweetenInputMode,
            Focus::SweetenHorzOffset2 => Focus::SweetenInput2,
            Focus::SweetenHorzOffset3 => Focus::SweetenInput3,
            Focus::LatchToggle => Focus::SweetenHorzOffset3,
            Focus::ArpToggle | Focus::ArpDivision | Focus::ArpMode => Focus::LatchToggle,
            Focus::ArpTimingToggle => Focus::ArpToggle,
            Focus::ArpRateValue => Focus::ArpTimingToggle,
            Focus::ArpTriplet => Focus::ArpDivision,
            Focus::ArpDotted => Focus::ArpTriplet,
            Focus::ArpOctave => Focus::ArpMode,
            _ => current,
        },
        "Up" => match current {
            Focus::Divisions | Focus::Interval => Focus::Channel(0),
            Focus::GridModeToggle => Focus::Divisions,
            Focus::GridEdo => Focus::Divisions,
            Focus::GridRefPitch => Focus::Interval,
            Focus::GridCapo => if ui_state.grid_unequal_toggle {Focus::GridOpen(1)} else {Focus::GridRefPitch},
            Focus::GridOctave => Focus::GridRefPitch,
            Focus::Channel(_) => Focus::Input,
            Focus::CommandInput => Focus::SweetenInput3,
            Focus::SweetenInput3 => Focus::SweetenInput2,
            Focus::SweetenHorzOffset3 => Focus::SweetenHorzOffset2,
            Focus::SweetenInput2 => Focus::SweetenMeantone,
            Focus::SweetenHorzOffset2 => Focus::SweetenInputMode,
            Focus::SweetenMeantone => Focus::SweetenToggle,
            Focus::SweetenOddLimit => Focus::SweetenStrength,
            Focus::SweetenInputMode => Focus::SweetenCentering,
            Focus::SweetenLookbackMs => Focus::SweetenScaling,
            Focus::SweetenToggle | Focus::SweetenStrength | Focus::SweetenCentering | Focus::SweetenScaling => {
                if ui_state.grid_unequal_toggle { Focus::GridUnequal(0) } else { Focus::GridOpen(7) }
            }
            Focus::GridOpen(i) if i > 0 => Focus::GridOpen(i - 1),
            Focus::GridOpen(0) => Focus::Divisions,
            Focus::GridUnequal(_) => Focus::GridUnequalToggle,
            Focus::GridUnequalToggle => if ui_state.grid_unequal_toggle {
                if sweeten_locked { Focus::GridRefPitch } else if ui_state.grid_is_ji { Focus::GridModeToggle } else { Focus::GridEdo }
            } else { Focus::GridHoriz },
            Focus::Notepad => Focus::Channel(0),
            Focus::LatchToggle => Focus::SweetenHorzOffset3,
            Focus::ArpToggle | Focus::ArpTimingToggle | Focus::ArpRateValue => Focus::Notepad,
            Focus::ArpDivision => Focus::ArpToggle,
            Focus::ArpTriplet => Focus::ArpTimingToggle,
            Focus::ArpDotted => Focus::ArpRateValue,
            Focus::ArpMode => if arp_tempo { Focus::ArpDivision } else { Focus::ArpToggle },
            Focus::ArpOctave => if arp_tempo { Focus::ArpDotted } else { Focus::ArpRateValue },
            _ => current,
        },
        "Down" => match current {
            Focus::Input | Focus::Output | Focus::Mode | Focus::PitchBend | Focus::Channel(_) => Focus::Divisions,
            Focus::Notepad => Focus::ArpToggle,
            Focus::GridModeToggle => if ui_state.grid_unequal_toggle {Focus::GridUnequalToggle} else {Focus::GridHoriz},
            Focus::GridEdo => if ui_state.grid_unequal_toggle {Focus::GridUnequalToggle} else {Focus::GridHoriz},
            Focus::GridOpen(i) if i < 7 => Focus::GridOpen(i + 1),
            Focus::GridOpen(7) => Focus::SweetenToggle,
            Focus::GridHoriz => Focus::GridUnequalToggle,
            Focus::GridCapo => Focus::GridUnequalToggle,
            Focus::GridOctave => Focus::GridUnequalToggle,
            Focus::Divisions => Focus::GridOpen(0),
            Focus::Interval => Focus::GridRefPitch,
            Focus::GridRefPitch => Focus::GridOctave,
            Focus::GridUnequalToggle => if ui_state.grid_unequal_toggle {Focus::GridUnequal(0)} else {Focus::SweetenToggle},
            Focus::GridUnequal(_) => Focus::SweetenToggle,
            Focus::SweetenToggle => Focus::SweetenMeantone,
            Focus::SweetenStrength => Focus::SweetenOddLimit,
            Focus::SweetenCentering => Focus::SweetenInputMode,
            Focus::SweetenScaling => Focus::SweetenLookbackMs,
            Focus::SweetenMeantone | Focus::SweetenOddLimit => Focus::SweetenInput2,
            Focus::SweetenInputMode | Focus::SweetenLookbackMs => Focus::SweetenHorzOffset2,
            Focus::SweetenInput2 => Focus::SweetenInput3,
            Focus::SweetenHorzOffset2 => Focus::SweetenHorzOffset3,
            Focus::SweetenInput3 | Focus::SweetenHorzOffset3 => Focus::CommandInput,
            Focus::LatchToggle => Focus::CommandInput,
            Focus::ArpToggle => if arp_tempo { Focus::ArpDivision } else { Focus::ArpMode },
            Focus::ArpTimingToggle => if arp_tempo { Focus::ArpTriplet } else { Focus::ArpMode },
            Focus::ArpRateValue => if arp_tempo { Focus::ArpDotted } else { Focus::ArpOctave },
            Focus::ArpDivision | Focus::ArpTriplet => Focus::ArpMode,
            Focus::ArpDotted => Focus::ArpOctave,
            Focus::ArpMode | Focus::ArpOctave => Focus::CommandInput,
            _ => current,
        },
        _ => current,
    }
}

// --- UI COMPONENT RENDERING ---

fn render_settings_panel(f: &mut Frame, ui_state: &UiState, midi_state: &MidiState, area: Rect) {
    let mut top_row = vec![];

    top_row.extend(render_labeled("Input Device: ", 0));
    let in_str = format!("[ {} ]", ui_state.in_ports.get(ui_state.selected_in).unwrap_or(&"None".to_string()));
    let in_style = if ui_state.focus == Focus::Input { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    top_row.push(Span::styled(in_str, in_style)); top_row.push(Span::raw("   "));

    top_row.extend(render_labeled("Output Device: ", 0));
    let out_str = format!("[ {} ]", ui_state.out_ports.get(ui_state.selected_out).unwrap_or(&"None".to_string()));
    let out_style = if ui_state.focus == Focus::Output { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    top_row.push(Span::styled(out_str, out_style)); top_row.push(Span::raw("   "));

    top_row.extend(render_labeled("Output Type: ", 7));
    let mode_str = if midi_state.is_mpe { "< MPE >" } else { "< Multi-timbral >" };
    let mode_style = if ui_state.focus == Focus::Mode { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    top_row.push(Span::styled(mode_str, mode_style)); top_row.push(Span::raw("   "));

    top_row.extend(render_labeled("PB Range: ", 0));
    let pb_str = if ui_state.is_editing_pb { format!("< {}_ >", ui_state.pb_input) } else { format!("[ {} ]", midi_state.pitch_bend_range) };
    let pb_style = if ui_state.focus == Focus::PitchBend { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    top_row.push(Span::styled(pb_str, pb_style));

    let mut dots_row = vec![Span::raw("MIDI In: ")];
    let in_dot_color = if midi_state.input_flash > 0 { Color::Cyan } else { Color::DarkGray };
    dots_row.push(Span::styled("•", Style::default().fg(in_dot_color))); 
    dots_row.extend(render_labeled("   Channels Out: ",3));
    for i in 0..16 {
        let mut dot_style = Style::default();
        if midi_state.output_flash[i] > 0 { dot_style = dot_style.fg(Color::White).add_modifier(Modifier::BOLD); } 
        else if midi_state.channel_enabled[i] { dot_style = dot_style.fg(Color::Gray); } else { dot_style = dot_style.fg(Color::DarkGray); }
        if ui_state.focus == Focus::Channel(i) { dot_style = dot_style.bg(Color::DarkGray); }
        dots_row.push(Span::styled("• ", dot_style));
    }

    f.render_widget(Paragraph::new(vec![Line::raw(""), Line::from(top_row), Line::raw(""), Line::from(dots_row)]).block(Block::default().title(" Settings ").borders(Borders::ALL).border_style(Style::default().fg(Color::Green))).wrap(Wrap { trim: true }), area);
}

fn render_presets_panel(f: &mut Frame, ui_state: &UiState, area: Rect) {
    let presets_text = "  1   2   3   4   5   6   7   8   9   |  Shift+P, Num to Load  |  Shift+S, Num to Save";
    let p_color = if ui_state.pending_action.is_some() { Color::Yellow } else { Color::Green };
    f.render_widget(Paragraph::new(presets_text).block(Block::default().title(" Presets ").borders(Borders::ALL).border_style(Style::default().fg(p_color))), area);
}

fn render_equal_division_panel(f: &mut Frame, ui_state: &UiState, area: Rect) {
    let mut ed_row = vec![];
    ed_row.extend(render_labeled("Divisions: ", 0));
    let div_str = if ui_state.is_editing_divisions { format!("< {}_ >", ui_state.divisions_input) } else { format!("[ {} ]", ui_state.divisions_input) };
    let div_style = if ui_state.focus == Focus::Divisions { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    ed_row.push(Span::styled(div_str, div_style)); ed_row.push(Span::raw("      "));

    ed_row.extend(render_labeled("Interval to Divide: ", 1));
    let int_str = if ui_state.is_editing_interval { format!("< {}_ >", ui_state.interval_input) } else { format!("[ {} ]", ui_state.interval_input) };
    let int_style = if ui_state.focus == Focus::Interval { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };
    ed_row.push(Span::styled(int_str, int_style));
    
    f.render_widget(Paragraph::new(Line::from(ed_row)).block(Block::default().title(" Equal Division ").borders(Borders::ALL).border_style(Style::default().fg(Color::Green))), area);
}

fn render_grid_panel(f: &mut Frame, ui_state: &UiState, midi_state: &MidiState, area: Rect) {
    let sweeten_locked = midi_state.sweetener_enabled;
    let is_sweeten_grid = sweeten_locked && ui_state.sweeten_input_mode == EdostepInputMode::GuitarGrid;
    let grid_title = if sweeten_locked {
        " Guitar Grid (41-EDO Locked) "
    } else {
        " Guitar Grid "
    };
    let grid_border = if is_sweeten_grid { Color::Cyan } else { Color::Green };
    let grid_block = Block::default().title(grid_title).borders(Borders::ALL).border_style(Style::default().fg(grid_border));
    let inner_grid_area = grid_block.inner(area);
    f.render_widget(grid_block, area);

    let grid_splits = Layout::default().direction(Direction::Horizontal).constraints([Constraint::Length(12), Constraint::Min(1)].as_ref()).split(inner_grid_area);

    let mut string_lines = vec![];
    for i in 0..8 {
        let string_idx = i; 
        let string_num = string_idx + 1; 
        let mut line = Vec::new();

        if i == 0 { line.push(Span::styled("S", Style::default().add_modifier(Modifier::UNDERLINED))); } else { line.push(Span::raw("S")); }

        line.push(Span::raw(format!("{}: ", string_num)));
        line.push(fmt_box(ui_state, Focus::GridOpen(string_idx), &ui_state.grid_open[string_idx]));
        string_lines.push(Line::from(line));
    }
    f.render_widget(Paragraph::new(string_lines), grid_splits[0]);
    
    let mut g_row1 = vec![];
    let effective_is_ji = !sweeten_locked && ui_state.grid_is_ji;
    
    let mode_str = if effective_is_ji { "[JI ]" } else { "[EDO]" };
    let mode_style = if sweeten_locked {
        Style::default().fg(Color::DarkGray)
    } else if ui_state.focus == Focus::GridModeToggle {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    g_row1.extend(render_labeled("Mode: ", 0));
    g_row1.push(Span::styled(mode_str, mode_style));

    if sweeten_locked {
        g_row1.extend(render_labeled("  EDO: ", 2));
        g_row1.push(Span::styled("[41]", Style::default().fg(Color::DarkGray)));
    } else if !effective_is_ji {
        g_row1.extend(render_labeled("  EDO: ", 2)); 
        g_row1.push(fmt_box(ui_state, Focus::GridEdo, &ui_state.grid_edo));
    } else {
        g_row1.push(Span::raw("             ")); // Pad width to align Ref Hz
    }

    g_row1.extend(render_labeled("  Ref Hz: ", 7)); g_row1.push(fmt_box(ui_state, Focus::GridRefPitch, &ui_state.grid_ref_pitch));
    
    let mut g_row2 = vec![];
    let horiz_label = if effective_is_ji { "Horiz Int: " } else { "Horiz Step: " };
    g_row2.extend(render_labeled(horiz_label, 0));
    
    let mut h_step_span = fmt_box(ui_state, Focus::GridHoriz, &ui_state.grid_horiz);
    if ui_state.grid_unequal_toggle { h_step_span = Span::styled(format!("[ {} ]", ui_state.grid_horiz), Style::default().fg(Color::DarkGray)); }
    g_row2.push(h_step_span);
    g_row2.extend(render_labeled("  Capo: ", 3)); g_row2.push(fmt_box(ui_state, Focus::GridCapo, &ui_state.grid_capo));
    g_row2.extend(render_labeled("  Octave: ", 6)); g_row2.push(fmt_box(ui_state, Focus::GridOctave, &ui_state.grid_octave));

    let checkbox = if ui_state.grid_unequal_toggle { "[x] " } else { "[ ] " };
    let focus_style = if ui_state.focus == Focus::GridUnequalToggle { Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD) } else { Style::default() };

    let mut g_row3 = vec![Span::styled(checkbox, focus_style)];
    g_row3.extend(render_labeled("Unequal Frets", 0));

    for span in &mut g_row3[1..] { span.style = span.style.patch(focus_style); }
    
    let step_label = if effective_is_ji { "Intervals: " } else { "Steps: " };
    let mut g_row4 = vec![Span::raw(step_label)];
    if ui_state.grid_unequal_toggle {
        for i in 0..8 {
            g_row4.push(fmt_box(ui_state, Focus::GridUnequal(i), &ui_state.grid_unequal[i]));
            g_row4.push(Span::raw(" "));
        }
    }

    f.render_widget(Paragraph::new(vec![Line::from(g_row1), Line::from(g_row2), Line::raw(""), Line::from(g_row3), Line::from(g_row4)]), grid_splits[1]);
}

fn render_sweetener_panel(f: &mut Frame, ui_state: &UiState, midi_state: &MidiState, area: Rect) {
    let is_active = midi_state.sweetener_enabled;
    let is_latched = is_active && midi_state.sweetener_latched;
    let border_color = if is_latched {
        Color::Magenta
    } else if is_active {
        Color::Cyan
    } else {
        Color::Green
    };
    let title = if is_latched {
        " Sweetkeys (41 EDO) (LATCHED | l: Unlatch) "
    } else if is_active {
        " Sweetkeys (41 EDO) (Active | l: Latch) "
    } else {
        " Sweetkeys (41 EDO) "
    };

    let focus_style = |target: Focus| {
        if ui_state.focus == target {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        }
    };

    let toggle_str = if is_active { "[ON ]" } else { "[OFF]" };
    let strength_str = if ui_state.is_editing_sweeten_strength {
        format!("<{:>3}%>", ui_state.sweeten_strength)
    } else {
        format!("[{:>3}%]", ui_state.sweeten_strength)
    };
    let strength_style = if ui_state.is_editing_sweeten_strength {
        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    } else {
        focus_style(Focus::SweetenStrength)
    };
    let center_str = match ui_state.sweeten_centering {
        CenteringMethod::MinMax => "[MinMax ]",
        CenteringMethod::ZeroSum => "[ZeroSum]",
    };
    let scale_str = match ui_state.sweeten_scaling {
        SweetenScaling::Clamp => "[Clamp ]",
        SweetenScaling::Linear => "[Linear]",
    };
    let meantone_str = if ui_state.sweeten_meantone { "[On ]" } else { "[Off]" };
    let odd_str = if ui_state.is_editing_sweeten_odd_limit {
        format!("<{:>2}>", ui_state.sweeten_odd_limit)
    } else {
        format!("[{:>2}]", ui_state.sweeten_odd_limit)
    };
    let odd_style = if ui_state.is_editing_sweeten_odd_limit {
        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    } else {
        focus_style(Focus::SweetenOddLimit)
    };
    let input_str = match ui_state.sweeten_input_mode {
        EdostepInputMode::QtrFifths => "[QtrFifths   ]",
        EdostepInputMode::VMaj3rdsKite => "[vMaj3rdsKite]",
        EdostepInputMode::FourthsFull41 => "[4thsFull41  ]",
        EdostepInputMode::GuitarGrid => "[GtrGrid     ]",
    };
    let lookback_str = if ui_state.is_editing_sweeten_lookback {
        format!("<{}_>", ui_state.sweeten_lookback_input)
    } else {
        format!("[{}]", ui_state.sweeten_lookback_input)
    };

    let mut row1 = vec![];
    row1.extend(render_labeled("Sweeten: ", 1));
    row1.push(Span::styled(toggle_str, focus_style(Focus::SweetenToggle)));
    row1.push(Span::raw("  Strength: "));
    row1.push(Span::styled(strength_str, strength_style));
    row1.push(Span::raw("  Center: "));
    row1.push(Span::styled(center_str, focus_style(Focus::SweetenCentering)));
    row1.push(Span::raw("  Scale: "));
    row1.push(Span::styled(scale_str, focus_style(Focus::SweetenScaling)));

    let row2 = vec![
        Span::raw("Meantone: "),
        Span::styled(meantone_str, focus_style(Focus::SweetenMeantone)),
        Span::raw(" OddLim: "),
        Span::styled(odd_str, odd_style),
        Span::raw(" Grid Map: "),
        Span::styled(input_str, focus_style(Focus::SweetenInputMode)),
        Span::raw(" Lookback: "),
        Span::styled(lookback_str, focus_style(Focus::SweetenLookbackMs)),
        Span::raw("ms"),
    ];

    let in2_name = ui_state
        .selected_in_2
        .and_then(|idx| ui_state.in_ports.get(idx))
        .map(String::as_str)
        .unwrap_or("None");
    let in3_name = ui_state
        .selected_in_3
        .and_then(|idx| ui_state.in_ports.get(idx))
        .map(String::as_str)
        .unwrap_or("None");
    let off2_str = if ui_state.is_editing_sweeten_offset_2 {
        format!("<{}_>", ui_state.sweeten_horz_offset_2)
    } else {
        format!("[{}]", ui_state.sweeten_horz_offset_2)
    };
    let off3_str = if ui_state.is_editing_sweeten_offset_3 {
        format!("<{}_>", ui_state.sweeten_horz_offset_3)
    } else {
        format!("[{}]", ui_state.sweeten_horz_offset_3)
    };

    let row3 = vec![
        Span::raw("Input Device 2: "),
        Span::styled(format!("[ {} ]", in2_name), focus_style(Focus::SweetenInput2)),
        Span::raw("   Horz Offset: "),
        Span::styled(off2_str, focus_style(Focus::SweetenHorzOffset2)),
    ];

    let row4 = vec![
        Span::raw("Input Device 3: "),
        Span::styled(format!("[ {} ]", in3_name), focus_style(Focus::SweetenInput3)),
        Span::raw("   Horz Offset: "),
        Span::styled(off3_str, focus_style(Focus::SweetenHorzOffset3)),
    ];

    let status_style = if is_latched {
        Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)
    } else if is_active {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let row5 = vec![
        Span::raw("Status: "),
        Span::styled(&midi_state.last_sweeten_summary, status_style),
    ];

    f.render_widget(
        Paragraph::new(vec![
            Line::from(row1),
            Line::from(row2),
            Line::from(row3),
            Line::from(row4),
            Line::from(row5),
        ])
        .block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color)),
        ),
        area,
    );
}

fn render_file_panel(f: &mut Frame, ui_state: &UiState, area: Rect) {
    let file_border_color = if ui_state.focus == Focus::Notepad { if ui_state.is_typing_in_notepad { Color::White } else { Color::Yellow }} else { Color::Green };
    let file_block = Block::default().title(" File ").borders(Borders::ALL).border_style(Style::default().fg(file_border_color));
    let file_area = file_block.inner(area);
    f.render_widget(file_block, area);

    let file_splits = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Length(1), Constraint::Min(5)].as_ref())
        .split(file_area);

    let scl_tab = Line::from(vec![Span::raw(" SCL ")]);
    let kbm_tab = Line::from(vec![Span::raw(" KBM ")]);

    let tabs = Tabs::new(vec![scl_tab, kbm_tab])
        .select(ui_state.active_file_tab)
        .highlight_style(Style::default().add_modifier(Modifier::UNDERLINED)) 
        .divider("|");
    f.render_widget(tabs, file_splits[0]);

    let btn_text = " Load .scl/.kbm (Shift+O)  Clear .scl (Shift+C)  Clear .kbm (Shift+K) ";
    f.render_widget(Paragraph::new(btn_text), file_splits[1]);

    if ui_state.active_file_tab == 0 { f.render_widget(&ui_state.scl_textarea, file_splits[2]); } 
    else { f.render_widget(&ui_state.kbm_textarea, file_splits[2]); }
}

fn render_latch_panel(f: &mut Frame, ui_state: &UiState, midi_state: &MidiState, area: Rect) {
    let is_active = ui_state.latch_enabled;
    let border_color = if is_active { Color::Cyan } else { Color::Green };
    let toggle_style = if ui_state.focus == Focus::LatchToggle {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let toggle_str = if is_active { "[ON ]" } else { "[OFF]" };
    let sust_count = midi_state.latched_sustained_count();
    let status_line = if is_active {
        Line::from(Span::styled(
            format!("Sust: {}", sust_count),
            Style::default().fg(Color::Cyan),
        ))
    } else {
        Line::from(Span::styled("Shift+L", Style::default().fg(Color::DarkGray)))
    };

    f.render_widget(
        Paragraph::new(vec![
            Line::raw(""),
            Line::from(vec![
                Span::raw("Latch: "),
                Span::styled(toggle_str, toggle_style),
            ]),
            Line::raw(""),
            status_line,
        ])
        .block(
            Block::default()
                .title(" Latch ")
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color)),
        ),
        area,
    );
}

fn render_arp_panel(f: &mut Frame, ui_state: &UiState, midi_state: &MidiState, area: Rect) {
    let is_active = ui_state.arp_enabled;
    let border_color = if is_active { Color::Cyan } else { Color::Green };
    let title = if is_active {
        " Arp (Active | Shift+A) "
    } else {
        " Arp (Shift+A) "
    };

    let focus_style = |target: Focus| {
        if ui_state.focus == target {
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        }
    };

    let toggle_str = if is_active { "[ON ]" } else { "[OFF]" };
    let is_tempo = ui_state.arp_timing_mode == ArpTimingMode::Tempo;
    let timing_str = if is_tempo { "[Tempo]" } else { "[Ms   ]" };
    let rate_buf = if is_tempo {
        &ui_state.arp_bpm_input
    } else {
        &ui_state.arp_ms_input
    };
    let rate_str = if ui_state.is_editing_arp_rate {
        format!("<{}_>", rate_buf)
    } else {
        format!("[{}]", rate_buf)
    };

    let row1 = vec![
        Span::raw("Arpeggiate: "),
        Span::styled(toggle_str, focus_style(Focus::ArpToggle)),
        Span::raw("  "),
        Span::styled(timing_str, focus_style(Focus::ArpTimingToggle)),
        Span::raw(" "),
        Span::styled(rate_str, focus_style(Focus::ArpRateValue)),
    ];

    let step_ms = ui_state.build_arp_config().step_duration_ms();
    let row2 = if is_tempo {
        let div_str = if ui_state.is_editing_arp_division {
            format!("<{}>", ui_state.arp_division.label())
        } else {
            format!("[{}]", ui_state.arp_division.label())
        };
        let div_style = if ui_state.is_editing_arp_division {
            Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
        } else {
            focus_style(Focus::ArpDivision)
        };
        let trip_str = if ui_state.arp_triplet { "[x]" } else { "[ ]" };
        let dot_str = if ui_state.arp_dotted { "[x]" } else { "[ ]" };
        vec![
            Span::raw("Div:"),
            Span::styled(div_str, div_style),
            Span::raw(" Triplet:"),
            Span::styled(trip_str, focus_style(Focus::ArpTriplet)),
            Span::raw(" Dotted:"),
            Span::styled(dot_str, focus_style(Focus::ArpDotted)),
        ]
    } else {
        vec![Span::styled(
            format!("Interval: {:.1} ms between notes", step_ms),
            Style::default().fg(Color::DarkGray),
        )]
    };

    let mode_str = if ui_state.is_editing_arp_mode {
        format!("<{}>", ui_state.arp_mode.label())
    } else {
        format!("[{}]", ui_state.arp_mode.label())
    };
    let mode_style = if ui_state.is_editing_arp_mode {
        Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)
    } else {
        focus_style(Focus::ArpMode)
    };
    let oct_str = if ui_state.is_editing_arp_octave {
        format!("<{}_>", ui_state.arp_octave_input)
    } else {
        format!("[{}]", ui_state.arp_octave_input)
    };
    let row3 = vec![
        Span::raw("Arp Mode: "),
        Span::styled(mode_str, mode_style),
        Span::raw("  Oct: "),
        Span::styled(oct_str, focus_style(Focus::ArpOctave)),
    ];

    let held_count = midi_state.arp_runtime.held_notes.len();
    let status_text = if is_active {
        format!("Held: {} | Step: {:.1}ms", held_count, step_ms)
    } else {
        "Inactive".to_string()
    };
    let status_style = if is_active {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let row4 = vec![Span::raw("Status: "), Span::styled(status_text, status_style)];

    f.render_widget(
        Paragraph::new(vec![
            Line::from(row1),
            Line::from(row2),
            Line::from(row3),
            Line::from(row4),
        ])
        .block(
            Block::default()
                .title(title)
                .borders(Borders::ALL)
                .border_style(Style::default().fg(border_color)),
        ),
        area,
    );
}

fn render_logs_panel(f: &mut Frame, ui_state: &UiState, area: Rect) {
    let log_block = Block::default().title(" Logs ").borders(Borders::ALL).border_style(Style::default().fg(Color::Green));
    let log_area = log_block.inner(area);
    
    let visible_lines = log_area.height as usize;
    let start_idx = ui_state.logs.len().saturating_sub(visible_lines);
    
    let log_text = ui_state.logs[start_idx..].join("\n");
    f.render_widget(Paragraph::new(log_text).block(log_block), area);
}

fn render_command_panel(f: &mut Frame, ui_state: &UiState, area: Rect) {
    let input_style = if ui_state.focus == Focus::CommandInput { Style::default().fg(Color::Yellow) } else { Style::default() };
    f.render_widget(Paragraph::new(format!("> {}", ui_state.input)).style(input_style).block(Block::default().title(" Command Input ").borders(Borders::ALL).border_style(input_style)), area);
}

// --- MAIN LOOP ---

pub fn run_tui(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    ui_state: &mut UiState,
    state_mutex: Arc<Mutex<MidiState>>
) -> Result<UiAction, Box<dyn std::error::Error>> {

    loop {
        let active_color = if ui_state.focus == Focus::Notepad { if ui_state.is_typing_in_notepad { Color::White } else { Color::Yellow }} else { Color::Green };
        ui_state.scl_textarea.set_block(Block::default().borders(Borders::TOP).border_style(Style::default().fg(if ui_state.active_file_tab == 0 { active_color } else { Color::DarkGray })));
        ui_state.kbm_textarea.set_block(Block::default().borders(Borders::TOP).border_style(Style::default().fg(if ui_state.active_file_tab == 1 { active_color } else { Color::DarkGray })));

        terminal.draw(|f| {
            let main_chunks = Layout::default()
                .direction(Direction::Vertical)
                .margin(1)
                .constraints([
                    Constraint::Length(7),
                    Constraint::Length(3),
                    Constraint::Min(20),
                    Constraint::Length(6),
                    Constraint::Length(3)
                ].as_ref())
                .split(f.area());

            let middle_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Percentage(58),
                    Constraint::Percentage(42),
                ].as_ref())
                .split(main_chunks[2]);

            let bottom_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([
                    Constraint::Min(20),
                    Constraint::Length(14),
                    Constraint::Percentage(42),
                ].as_ref())
                .split(main_chunks[3]);

            let left_chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(10),
                    Constraint::Length(7),
                ].as_ref())
                .split(middle_chunks[0]);

            let midi_state = state_mutex.lock().unwrap();

            render_settings_panel(f, ui_state, &midi_state, main_chunks[0]);
            render_presets_panel(f, ui_state, main_chunks[1]);
            render_equal_division_panel(f, ui_state, left_chunks[0]);
            render_grid_panel(f, ui_state, &midi_state, left_chunks[1]);
            render_sweetener_panel(f, ui_state, &midi_state, left_chunks[2]);
            render_file_panel(f, ui_state, middle_chunks[1]);
            render_logs_panel(f, ui_state, bottom_chunks[0]);
            render_latch_panel(f, ui_state, &midi_state, bottom_chunks[1]);
            render_arp_panel(f, ui_state, &midi_state, bottom_chunks[2]);
            render_command_panel(f, ui_state, main_chunks[4]);

            // Draw the Menu on top of everything if active
            if ui_state.is_menu_active {
                let term_area = f.area();

                let (x_pos, raw_y) = match ui_state.focus {
                    Focus::Input => (16, 3),
                    Focus::Output => (46, 3), // "Input Device" + Value + padding
                    Focus::SweetenInput2 | Focus::SweetenInput3 => {
                        (left_chunks[2].x + 16, left_chunks[2].y.saturating_sub(2))
                    }
                    _ => (16, 3),
                };

                let width = 40.min(term_area.width.saturating_sub(x_pos));
                let height = 12.min(term_area.height.saturating_sub(3));
                let y_pos = raw_y.min(term_area.height.saturating_sub(height));

                let popup_area = Rect::new(x_pos, y_pos, width, height);

                let menu = Menu::new();
                f.render_stateful_widget(menu, popup_area, &mut ui_state.menu_state);
            }
        })?;
        if event::poll(Duration::from_millis(30))? {
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                if let KeyCode::Char(c) = key.code {
                        if let Some(action) = ui_state.pending_action {
                            if c.is_ascii_digit() && c != '0' {
                                let preset_key = format!("preset{}", c);
                                
                                if action == 'P' {
                                    if let Some(ui_action) = ui_state.load_preset(state_mutex.clone(), &preset_key) {
                                        ui_state.pending_action = None;
                                        return Ok(ui_action);
                                    }
                                } else if action == 'S' {
                                    ui_state.save_preset(state_mutex.clone(), &preset_key);
                                }
                            } else { ui_state.logs.push("Cancelled.".to_string()); }
                            ui_state.pending_action = None;
                            continue;
                        }

                        if !ui_state.is_editing_grid
                            && !ui_state.is_editing_divisions
                            && !ui_state.is_editing_interval
                            && !ui_state.is_editing_sweeten_lookback
                            && !ui_state.is_editing_sweeten_strength
                            && !ui_state.is_editing_sweeten_odd_limit
                            && !ui_state.is_editing_sweeten_offset_2
                            && !ui_state.is_editing_sweeten_offset_3
                            && !ui_state.is_editing_arp_rate
                            && !ui_state.is_editing_arp_division
                            && !ui_state.is_editing_arp_mode
                            && !ui_state.is_editing_arp_octave
                            && !ui_state.is_menu_active
                            && !ui_state.is_editing_pb
                            && !ui_state.is_typing_in_notepad
                        {
                            match c {
                                'P' => { ui_state.pending_action = Some('P'); ui_state.logs.push("Press 1-9 to LOAD, or any other key to cancel.".to_string()); continue; }
                                'S' => { ui_state.pending_action = Some('S'); ui_state.logs.push("Press 1-9 to SAVE, or any other key to cancel.".to_string()); continue; }
                                'A' => {
                                    ui_state.arp_enabled = !ui_state.arp_enabled;
                                    ui_state.apply_arp_change(state_mutex.clone());
                                    let status = if ui_state.arp_enabled { "ON" } else { "OFF" };
                                    ui_state.logs.push(format!("Arpeggiate {}.", status));
                                    ui_state.focus = Focus::ArpToggle;
                                    continue;
                                }
                                'L' => {
                                    ui_state.latch_enabled = !ui_state.latch_enabled;
                                    set_latch_enabled(&mut state_mutex.lock().unwrap(), ui_state.latch_enabled);
                                    let status = if ui_state.latch_enabled { "ON" } else { "OFF" };
                                    ui_state.logs.push(format!("Latch {}.", status));
                                    ui_state.focus = Focus::LatchToggle;
                                    continue;
                                }
                                'O' => {
                                    disable_raw_mode()?; execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
                                    let scl_path = prompt_input("Enter path to .scl file (or Drag & Drop): ");
                                    let kbm_path = prompt_input("Enter path to .kbm file (or Drag & Drop, press Enter for default): ");
                                    execute!(terminal.backend_mut(), EnterAlternateScreen)?; enable_raw_mode()?; terminal.clear()?;
                                    
                                    let p_scl = scl_path.trim_matches('"').trim_matches('\'').trim();
                                    if let Ok(content) = std::fs::read_to_string(p_scl) {
                                        let lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
                                        ui_state.scl_textarea = ratatui_textarea::TextArea::new(lines);
                                        ui_state.active_file_tab = 0; 
                                    } else if !p_scl.is_empty() {
                                        ui_state.logs.push(format!("Failed to read SCL file: {}", p_scl));
                                    }

                                    let p_kbm = kbm_path.trim_matches('"').trim_matches('\'').trim();
                                    if let Ok(content) = std::fs::read_to_string(p_kbm) {
                                        let lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
                                        ui_state.kbm_textarea = ratatui_textarea::TextArea::new(lines);
                                    } else if p_kbm.is_empty() {
                                        let lines: Vec<String> = vec!["! Default KBM".into() , "!Number of Mapped Notes".into(), "0".into(), "!Bottom Note".into(), "0".into(), "!Top Note".into(), "127 ".into(), "!MIDI note for mapping".into(), "69 ".into(), "!MIDI note for Tuning".into(), "69 ".into(), "!Tuning Frequency".into(), "440.0 ".into(), "!Formal Octave".into(), "12 ".into(), "!Mapping list:".into()];
                                        ui_state.kbm_textarea = ratatui_textarea::TextArea::new(lines);
                                    } else {
                                        ui_state.logs.push(format!("Failed to read KBM file: {}", p_kbm));
                                    }
                                    ui_state.active_tuning_mode = "file".to_string();
                                    match crate::tuning::sync_notepad_tuning(state_mutex.clone(), ui_state.scl_textarea.lines(), ui_state.kbm_textarea.lines()) {
                                        Ok(msg) => ui_state.logs.push(msg), Err(e) => ui_state.logs.push(format!("Notepad Parse Error: {}", e))
                                    }
                                    continue;
                                }
                                'C' => {
                                    let lines: Vec<String> = vec!["!".into(), "12 EDO".into(), "12".into(), "!".into(), "100.0".into(), "200.0".into(), "300.0".into(), "400.0".into(), "500.0".into(), "600.0".into(), "700.0".into(), "800.0".into(), "900.0".into(), "1000.0".into(), "1100.0".into(), "2/1".into()];
                                    ui_state.scl_textarea = ratatui_textarea::TextArea::new(lines);
                                    ui_state.active_file_tab = 0;
                                    ui_state.active_tuning_mode = "file".to_string();
                                    match crate::tuning::sync_notepad_tuning(state_mutex.clone(), ui_state.scl_textarea.lines(), ui_state.kbm_textarea.lines()) {
                                        Ok(msg) => ui_state.logs.push(format!("Cleared SCL. {}", msg)), Err(e) => ui_state.logs.push(format!("Parse Error: {}", e))
                                    }
                                    continue;
                                }
                                'K' => {
                                    let lines: Vec<String> = vec!["! Default KBM".into() , "!Number of Mapped Notes".into(), "0".into(), "!Bottom Note".into(), "0".into(), "!Top Note".into(), "127 ".into(), "!MIDI note for mapping".into(), "69 ".into(), "!MIDI note for Tuning".into(), "69 ".into(), "!Tuning Frequency".into(), "440.0 ".into(), "!Formal Octave".into(), "12 ".into(), "!Mapping list:".into()];
                                    ui_state.kbm_textarea = ratatui_textarea::TextArea::new(lines);
                                    ui_state.active_file_tab = 1;
                                    ui_state.active_tuning_mode = "file".to_string();
                                    match crate::tuning::sync_notepad_tuning(state_mutex.clone(), ui_state.scl_textarea.lines(), ui_state.kbm_textarea.lines()) {
                                        Ok(msg) => ui_state.logs.push(format!("Cleared KBM. {}", msg)), Err(e) => ui_state.logs.push(format!("Parse Error: {}", e))
                                    }
                                    continue;
                                }
                                'l' if ui_state.is_sweeten_active() => {
                                    let mut s = state_mutex.lock().unwrap();
                                    match toggle_sweetener_latch(&mut s) {
                                        Ok(msg) => ui_state.logs.push(msg),
                                        Err(msg) => ui_state.logs.push(msg),
                                    }
                                    continue;
                                }
                                _ => {}
                            }

                            let new_focus = match c {
                                'i' => Some(Focus::Input),
                                'o' => Some(Focus::Output),
                                't' => Some(Focus::Mode),
                                'p' => Some(Focus::PitchBend),
                                'c' => Some(Focus::Channel(0)),
                                'd' => Some(Focus::Divisions),
                                'n' => Some(Focus::Interval),
                                'm' => if ui_state.is_sweeten_active() { None } else { Some(Focus::GridModeToggle) },
                                'e' => if ui_state.is_sweeten_active() || ui_state.grid_is_ji { None } else { Some(Focus::GridEdo) },
                                'r' | 'z' => Some(Focus::GridRefPitch),
                                'h' => Some(Focus::GridHoriz),
                                'a' => Some(Focus::GridCapo),
                                'v' => Some(Focus::GridOctave),
                                'u' => Some(Focus::GridUnequalToggle),
                                's' => Some(Focus::GridOpen(0)),
                                'w' => Some(Focus::SweetenToggle),
                                'f' => Some(Focus::Notepad),
                                'q' if ui_state.focus != Focus::CommandInput => Some(Focus::CommandInput), 
                                _ => None,
                            };

                            if let Some(f) = new_focus { ui_state.focus = f; continue; }
                        }
                    } else if key.code == KeyCode::Esc && ui_state.pending_action.is_some() {
                        ui_state.logs.push("Cancelled.".to_string());
                        ui_state.pending_action = None;
                        continue;
                    }

                    if ui_state.is_menu_active {
                        match key.code {
                            KeyCode::Char('0')
                                if ui_state.focus == Focus::SweetenInput2
                                    || ui_state.focus == Focus::SweetenInput3 =>
                            {
                                ui_state.is_menu_active = false;
                                ui_state.menu_state.reset();
                                let slot = if ui_state.focus == Focus::SweetenInput2 { 1 } else { 2 };
                                return Ok(UiAction::ChangeExtraInput(slot, None));
                            }
                            KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                                let idx = (c.to_digit(10).unwrap() - 1) as usize;
                                
                                let action = if ui_state.focus == Focus::Input && idx < ui_state.in_ports.len() {
                                    Some(MenuAction::SelectInput(idx))
                                } else if ui_state.focus == Focus::SweetenInput2 && idx < ui_state.in_ports.len() {
                                    Some(MenuAction::SelectInput2(Some(idx)))
                                } else if ui_state.focus == Focus::SweetenInput3 && idx < ui_state.in_ports.len() {
                                    Some(MenuAction::SelectInput3(Some(idx)))
                                } else if ui_state.focus == Focus::Output && idx < ui_state.out_ports.len() {
                                    Some(MenuAction::SelectOutput(idx))
                                } else {
                                    None
                                };

                                if let Some(act) = action {
                                    ui_state.is_menu_active = false;
                                    ui_state.menu_state.reset();
                                    match act {
                                        MenuAction::SelectInput(i) => return Ok(UiAction::ChangeInput(i)),
                                        MenuAction::SelectInput2(opt) => return Ok(UiAction::ChangeExtraInput(1, opt)),
                                        MenuAction::SelectInput3(opt) => return Ok(UiAction::ChangeExtraInput(2, opt)),
                                        MenuAction::SelectOutput(i) => return Ok(UiAction::ChangeOutput(i)),
                                    }
                                }
                            }
                            KeyCode::Up => ui_state.menu_state.up(),
                            KeyCode::Down => ui_state.menu_state.down(),
                            KeyCode::Left => ui_state.menu_state.left(),
                            KeyCode::Right => ui_state.menu_state.right(),
                            KeyCode::Enter => ui_state.menu_state.select(),
                            KeyCode::Esc => { 
                                ui_state.is_menu_active = false;
                                ui_state.menu_state.reset(); 
                            },
                            _ => {}
                        }

                        if let Some(MenuEvent::Selected(action)) = ui_state.menu_state.drain_events().next() {
                            ui_state.is_menu_active = false;
                            ui_state.menu_state.reset();
                            match action {
                                MenuAction::SelectInput(idx) => return Ok(UiAction::ChangeInput(idx)),
                                MenuAction::SelectInput2(opt) => return Ok(UiAction::ChangeExtraInput(1, opt)),
                                MenuAction::SelectInput3(opt) => return Ok(UiAction::ChangeExtraInput(2, opt)),
                                MenuAction::SelectOutput(idx) => return Ok(UiAction::ChangeOutput(idx)),
                            }
                        }
                        continue;
                    } else if ui_state.is_editing_sweeten_offset_2 || ui_state.is_editing_sweeten_offset_3 {
                        let is_slot_2 = ui_state.is_editing_sweeten_offset_2;
                        let (buf, clear_flag) = if is_slot_2 {
                            (&mut ui_state.sweeten_horz_offset_2, &mut ui_state.clear_sweeten_offset_2)
                        } else {
                            (&mut ui_state.sweeten_horz_offset_3, &mut ui_state.clear_sweeten_offset_3)
                        };
                        match key.code {
                            KeyCode::Char(c) if c.is_ascii_digit() || c == '-' => {
                                if *clear_flag {
                                    buf.clear();
                                    *clear_flag = false;
                                }
                                if (c == '-' && buf.is_empty()) || (c.is_ascii_digit() && buf.len() < 5) {
                                    buf.push(c);
                                }
                            }
                            KeyCode::Backspace => {
                                *clear_flag = false;
                                buf.pop();
                            }
                            KeyCode::Enter => {
                                let default_val = if is_slot_2 {
                                    DEFAULT_HORZ_OFFSET_2
                                } else {
                                    DEFAULT_HORZ_OFFSET_3
                                };
                                match buf.trim().parse::<i32>() {
                                    Ok(v) => *buf = v.to_string(),
                                    Err(_) => *buf = default_val.to_string(),
                                }
                                ui_state.is_editing_sweeten_offset_2 = false;
                                ui_state.is_editing_sweeten_offset_3 = false;
                                ui_state.apply_sweetener_change(state_mutex.clone(), true, false);
                            }
                            KeyCode::Esc => {
                                ui_state.is_editing_sweeten_offset_2 = false;
                                ui_state.is_editing_sweeten_offset_3 = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_arp_rate {
                        let is_tempo = ui_state.arp_timing_mode == ArpTimingMode::Tempo;
                        let buf = if is_tempo {
                            &mut ui_state.arp_bpm_input
                        } else {
                            &mut ui_state.arp_ms_input
                        };
                        match key.code {
                            KeyCode::Char(c) if c.is_ascii_digit() || c == '.' => {
                                if ui_state.clear_arp_rate {
                                    buf.clear();
                                    ui_state.clear_arp_rate = false;
                                }
                                if (c != '.' || !buf.contains('.')) && buf.len() < 7 {
                                    buf.push(c);
                                }
                            }
                            KeyCode::Backspace => {
                                ui_state.clear_arp_rate = false;
                                buf.pop();
                            }
                            KeyCode::Enter => {
                                let (min_v, max_v, fallback) = if is_tempo {
                                    (MIN_BPM, MAX_BPM, 120.0)
                                } else {
                                    (MIN_RATE_MS, MAX_RATE_MS, 250.0)
                                };
                                let val = buf
                                    .trim()
                                    .parse::<f32>()
                                    .ok()
                                    .filter(|v| v.is_finite())
                                    .map(|v| v.clamp(min_v, max_v))
                                    .unwrap_or(fallback);
                                *buf = format_compact_float(val);
                                ui_state.is_editing_arp_rate = false;
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Esc => {
                                ui_state.is_editing_arp_rate = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_arp_division {
                        match key.code {
                            KeyCode::Up | KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => {
                                ui_state.arp_division = ui_state.arp_division.step(1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Down | KeyCode::Left | KeyCode::Char('-') => {
                                ui_state.arp_division = ui_state.arp_division.step(-1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Enter | KeyCode::Esc => {
                                ui_state.is_editing_arp_division = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_arp_mode {
                        match key.code {
                            KeyCode::Up | KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => {
                                ui_state.arp_mode = ui_state.arp_mode.step(1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Down | KeyCode::Left | KeyCode::Char('-') => {
                                ui_state.arp_mode = ui_state.arp_mode.step(-1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Enter | KeyCode::Esc => {
                                ui_state.is_editing_arp_mode = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_arp_octave {
                        match key.code {
                            KeyCode::Char(c) if c.is_ascii_digit() => {
                                if ui_state.clear_arp_octave {
                                    ui_state.arp_octave_input.clear();
                                    ui_state.clear_arp_octave = false;
                                }
                                if ui_state.arp_octave_input.len() < 2 {
                                    ui_state.arp_octave_input.push(c);
                                }
                            }
                            KeyCode::Backspace => {
                                ui_state.clear_arp_octave = false;
                                ui_state.arp_octave_input.pop();
                            }
                            KeyCode::Enter => {
                                let val = ui_state
                                    .arp_octave_input
                                    .trim()
                                    .parse::<u8>()
                                    .unwrap_or(0)
                                    .min(MAX_OCTAVES);
                                ui_state.arp_octave_input = val.to_string();
                                ui_state.is_editing_arp_octave = false;
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Esc => {
                                ui_state.is_editing_arp_octave = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_sweeten_strength {
                        match key.code {
                            KeyCode::Up | KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => {
                                ui_state.sweeten_strength = ui_state.sweeten_strength.saturating_add(5).min(100);
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Down | KeyCode::Left | KeyCode::Char('-') => {
                                ui_state.sweeten_strength = ui_state.sweeten_strength.saturating_sub(5);
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Enter | KeyCode::Esc => {
                                ui_state.is_editing_sweeten_strength = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_sweeten_odd_limit {
                        match key.code {
                            KeyCode::Up | KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => {
                                ui_state.sweeten_odd_limit =
                                    sanitize_odd_limit(ui_state.sweeten_odd_limit.saturating_add(2))
                                        .min(MAX_ODD_LIMIT);
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Down | KeyCode::Left | KeyCode::Char('-') => {
                                ui_state.sweeten_odd_limit =
                                    sanitize_odd_limit(ui_state.sweeten_odd_limit.saturating_sub(2).max(MIN_ODD_LIMIT));
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Enter | KeyCode::Esc => {
                                ui_state.is_editing_sweeten_odd_limit = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_sweeten_lookback {
                        match key.code {
                            KeyCode::Char(c) if c.is_ascii_digit() => {
                                if ui_state.clear_sweeten_lookback {
                                    ui_state.sweeten_lookback_input.clear();
                                    ui_state.clear_sweeten_lookback = false;
                                }
                                if ui_state.sweeten_lookback_input.len() < 5 {
                                    ui_state.sweeten_lookback_input.push(c);
                                }
                            }
                            KeyCode::Backspace => {
                                ui_state.clear_sweeten_lookback = false;
                                ui_state.sweeten_lookback_input.pop();
                            }
                            KeyCode::Enter => {
                                if ui_state.sweeten_lookback_input.is_empty() {
                                    ui_state.sweeten_lookback_input = "100".to_string();
                                }
                                ui_state.is_editing_sweeten_lookback = false;
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Esc => {
                                ui_state.is_editing_sweeten_lookback = false;
                            }
                            _ => {}
                        }
                    } else if ui_state.is_editing_pb {
                        match key.code {
                            KeyCode::Char(c) if c.is_ascii_digit() => { 
                                if ui_state.clear_pb {
                                    ui_state.pb_input.clear();
                                    ui_state.clear_pb = false;
                                }
                                if ui_state.pb_input.len() < 3 { ui_state.pb_input.push(c); } 
                            }
                            KeyCode::Backspace => { 
                                ui_state.clear_pb = false;
                                ui_state.pb_input.pop(); 
                            }
                            KeyCode::Enter => {
                                if let Ok(val) = ui_state.pb_input.parse::<u8>() {
                                    state_mutex.lock().unwrap().pitch_bend_range = val.clamp(1, 96); 
                                    ui_state.logs.push(format!("Pitch bend range updated to {}", val.clamp(1, 96)));
                                }
                                ui_state.is_editing_pb = false;
                            }
                            KeyCode::Esc => { ui_state.is_editing_pb = false; }
                            _ => {}
                        }
                    } else if ui_state.is_editing_divisions || ui_state.is_editing_interval {
                        let (buf, flag) = if ui_state.is_editing_divisions { (&mut ui_state.divisions_input, &mut ui_state.clear_divisions) } else { (&mut ui_state.interval_input, &mut ui_state.clear_interval) };
                        match key.code {
                            KeyCode::Char(c) => { if *flag { buf.clear(); *flag = false; } buf.push(c); }
                            KeyCode::Backspace => { buf.pop(); }
                            KeyCode::Enter => {
                                ui_state.is_editing_divisions = false; ui_state.is_editing_interval = false;
                                ui_state.active_tuning_mode = "equal_division".to_string();
                                match apply_equal_division(state_mutex.clone(), &ui_state.divisions_input, &ui_state.interval_input) {
                                    Ok(msg) => ui_state.logs.push(msg), Err(e) => ui_state.logs.push(format!("ED Error: {}", e)),
                                }
                            }
                            KeyCode::Esc => { ui_state.is_editing_divisions = false; ui_state.is_editing_interval = false; }
                            _ => {}
                        }
                    } else if ui_state.is_typing_in_notepad {
                        match key.code {
                            KeyCode::Esc => { ui_state.is_typing_in_notepad = false; ui_state.logs.push("Exited Notepad.".to_string()); }
                            KeyCode::Tab => { ui_state.active_file_tab = if ui_state.active_file_tab == 0 { 1 } else { 0 }; }
                            KeyCode::Enter => {
                                if ui_state.active_file_tab == 0 { ui_state.scl_textarea.input(key); } else { ui_state.kbm_textarea.input(key); }
                                ui_state.active_tuning_mode = "file".to_string();
                                match crate::tuning::sync_notepad_tuning(state_mutex.clone(), ui_state.scl_textarea.lines(), ui_state.kbm_textarea.lines()) {
                                    Ok(msg) => ui_state.logs.push(msg), Err(e) => ui_state.logs.push(format!("Notepad Parse Error: {}", e)),
                                }
                            }
                            _ => { if ui_state.active_file_tab == 0 { ui_state.scl_textarea.input(key); } else { ui_state.kbm_textarea.input(key); } }

                        }
                    } else if ui_state.is_editing_grid {
                        match key.code {
                            KeyCode::Char(c) => {
                                if ui_state.clear_grid {
                                    match ui_state.focus {
                                        Focus::GridEdo => ui_state.grid_edo.clear(),
                                        Focus::GridRefPitch => ui_state.grid_ref_pitch.clear(), Focus::GridHoriz => ui_state.grid_horiz.clear(),
                                        Focus::GridCapo => ui_state.grid_capo.clear(), Focus::GridOctave => ui_state.grid_octave.clear(),
                                        Focus::GridOpen(i) => ui_state.grid_open[i].clear(), Focus::GridUnequal(i) => ui_state.grid_unequal[i].clear(),
                                        _ => {}
                                    }
                                    ui_state.clear_grid = false;
                                }
                                match ui_state.focus {
                                    Focus::GridEdo => ui_state.grid_edo.push(c),
                                    Focus::GridRefPitch => ui_state.grid_ref_pitch.push(c), Focus::GridHoriz => ui_state.grid_horiz.push(c),
                                    Focus::GridCapo => ui_state.grid_capo.push(c), Focus::GridOctave => ui_state.grid_octave.push(c),
                                    Focus::GridOpen(i) => ui_state.grid_open[i].push(c), Focus::GridUnequal(i) => ui_state.grid_unequal[i].push(c),
                                    _ => {}
                                }
                            }
                            KeyCode::Backspace => {
                                match ui_state.focus {
                                    Focus::GridEdo => { ui_state.grid_edo.pop(); },
                                    Focus::GridRefPitch => { ui_state.grid_ref_pitch.pop(); }, Focus::GridHoriz => { ui_state.grid_horiz.pop(); },
                                    Focus::GridCapo => { ui_state.grid_capo.pop(); }, Focus::GridOctave => { ui_state.grid_octave.pop(); },
                                    Focus::GridOpen(i) => { ui_state.grid_open[i].pop(); }, Focus::GridUnequal(i) => { ui_state.grid_unequal[i].pop(); },
                                    _ => {}
                                }
                            }
                            KeyCode::Enter => {
                                ui_state.apply_current_grid(state_mutex.clone());

                                // --- Auto-advance flow for spreadsheet entry ---
                                match ui_state.focus {
                                    Focus::GridOpen(i) if i < 7 => {
                                        ui_state.focus = Focus::GridOpen(i + 1);
                                        ui_state.clear_grid = true; 
                                    }
                                    Focus::GridUnequal(i) if i < 7 => {
                                        ui_state.focus = Focus::GridUnequal(i + 1);
                                        ui_state.clear_grid = true;
                                    }
                                    _ => {
                                        // Exit edit mode for the last items or any other grid field
                                        ui_state.is_editing_grid = false; 
                                    }
                                }
                            }
                            KeyCode::Esc => { ui_state.is_editing_grid = false; }
                            _ => {}
                        }
                    } else {
                        match key.code {
                            KeyCode::Down => ui_state.focus = move_focus(ui_state.focus, "Down", ui_state),
                            KeyCode::Up   => ui_state.focus = move_focus(ui_state.focus, "Up", ui_state),
                            KeyCode::Left => ui_state.focus = move_focus(ui_state.focus, "Left", ui_state),
                            KeyCode::Right=> ui_state.focus = move_focus(ui_state.focus, "Right", ui_state),
                            KeyCode::Enter => {
                                match ui_state.focus {
                                    Focus::Input => { 
                                        ui_state.is_menu_active = true;
                                        
                                        let items: Vec<MenuItem<MenuAction>> = ui_state.in_ports.iter().enumerate()
                                            .map(|(i, name)| MenuItem::item(format!("{}. {}", i + 1, name), MenuAction::SelectInput(i)))
                                            .collect();
                                            
                                        ui_state.menu_state = MenuState::new(vec![MenuItem::group("Select Input", items)]);
                                        ui_state.menu_state.down(); // Auto-open the dropdown
                                        
                                        for _ in 0..ui_state.selected_in+1 {
                                            ui_state.menu_state.down();
                                        }
                                    }
                                    Focus::Output => { 
                                        ui_state.is_menu_active = true;
                                        
                                        let items: Vec<MenuItem<MenuAction>> = ui_state.out_ports.iter().enumerate()
                                            .map(|(i, name)| MenuItem::item(format!("{}. {}", i + 1, name), MenuAction::SelectOutput(i)))
                                            .collect();
                                            
                                        ui_state.menu_state = MenuState::new(vec![MenuItem::group("Select Output", items)]);
                                        ui_state.menu_state.down(); // Auto-open the dropdown
                                        
                                        // Auto-highlight currently selected item
                                        for _ in 0..ui_state.selected_out+1 {
                                            ui_state.menu_state.down();
                                        }
                                    }
                                    Focus::PitchBend => { 
                                        ui_state.pb_input = state_mutex.lock().unwrap().pitch_bend_range.to_string(); 
                                        ui_state.is_editing_pb = true; 
                                        ui_state.clear_pb = true; 
                                    }
                                    Focus::Divisions => { ui_state.is_editing_divisions = true; ui_state.clear_divisions = true; }
                                    Focus::Interval => { ui_state.is_editing_interval = true; ui_state.clear_interval = true; }
                                    Focus::GridModeToggle => {
                                        if ui_state.is_sweeten_active() {
                                            ui_state.logs.push("Guitar Grid Mode & EDO are locked to 41-EDO while Sweeten is ON.".to_string());
                                        } else {
                                            ui_state.grid_is_ji = !ui_state.grid_is_ji;
                                            ui_state.apply_current_grid(state_mutex.clone());
                                        }
                                    }
                                    Focus::GridEdo => {
                                        if ui_state.is_sweeten_active() {
                                            ui_state.logs.push("Guitar Grid EDO is locked to 41 while Sweeten is ON.".to_string());
                                        } else {
                                            ui_state.is_editing_grid = true; ui_state.clear_grid = true;
                                        }
                                    }
                                    Focus::GridRefPitch | Focus::GridHoriz | Focus::GridCapo | Focus::GridOctave | Focus::GridOpen(_) | Focus::GridUnequal(_) => {
                                        ui_state.is_editing_grid = true; ui_state.clear_grid = true;
                                    }
                                    Focus::GridUnequalToggle => {
                                        ui_state.grid_unequal_toggle = !ui_state.grid_unequal_toggle;
                                        ui_state.apply_current_grid(state_mutex.clone());
                                    }
                                    Focus::Mode => {
                                        let mut s = state_mutex.lock().unwrap(); s.is_mpe = !s.is_mpe;
                                        if s.is_mpe { s.pitch_bend_range = 48; if let Some(conn) = &mut s.out_conn { send_mpe_configuration(conn, 15); } ui_state.logs.push("Switched to MPE. Pitch bend range locked to 48.".to_string()); } 
                                        else { s.pitch_bend_range = 12; ui_state.logs.push("Switched to Multi-timbral. Pitch bend range reset to 12.".to_string()); }
                                    }
                                    Focus::SweetenToggle => {
                                        if ui_state.is_sweeten_active() {
                                            if ui_state.sweeten_input_mode == EdostepInputMode::GuitarGrid
                                                || ui_state.pre_sweeten_mode == "guitar_grid"
                                            {
                                                ui_state.active_tuning_mode = "guitar_grid".to_string();
                                                ui_state.apply_current_grid(state_mutex.clone());
                                                ui_state.logs.push("Sweetkeys (41 EDO) disabled; restored Guitar Grid.".to_string());
                                            } else if ui_state.pre_sweeten_mode == "file" {
                                                ui_state.active_tuning_mode = "file".to_string();
                                                match crate::tuning::sync_notepad_tuning(state_mutex.clone(), ui_state.scl_textarea.lines(), ui_state.kbm_textarea.lines()) {
                                                    Ok(msg) => ui_state.logs.push(format!("Sweetkeys (41 EDO) disabled. {}", msg)),
                                                    Err(e) => ui_state.logs.push(format!("Notepad Parse Error: {}", e)),
                                                }
                                            } else {
                                                ui_state.active_tuning_mode = "equal_division".to_string();
                                                match apply_equal_division(state_mutex.clone(), &ui_state.divisions_input, &ui_state.interval_input) {
                                                    Ok(msg) => ui_state.logs.push(format!("Sweetkeys (41 EDO) disabled. {}", msg)),
                                                    Err(e) => ui_state.logs.push(format!("ED Error: {}", e)),
                                                }
                                            }
                                        } else {
                                            ui_state.apply_sweetener_change(state_mutex.clone(), true, true);
                                        }
                                    }
                                    Focus::SweetenStrength => {
                                        ui_state.is_editing_sweeten_strength = true;
                                    }
                                    Focus::SweetenCentering => {
                                        ui_state.sweeten_centering = match ui_state.sweeten_centering {
                                            CenteringMethod::MinMax => CenteringMethod::ZeroSum,
                                            CenteringMethod::ZeroSum => CenteringMethod::MinMax,
                                        };
                                        ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                                    }
                                    Focus::SweetenScaling => {
                                        ui_state.sweeten_scaling = match ui_state.sweeten_scaling {
                                            SweetenScaling::Clamp => SweetenScaling::Linear,
                                            SweetenScaling::Linear => SweetenScaling::Clamp,
                                        };
                                        ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                                    }
                                    Focus::SweetenMeantone => {
                                        ui_state.sweeten_meantone = !ui_state.sweeten_meantone;
                                        ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                                    }
                                    Focus::SweetenOddLimit => {
                                        ui_state.is_editing_sweeten_odd_limit = true;
                                    }
                                    Focus::SweetenInputMode => {
                                        ui_state.sweeten_input_mode = match ui_state.sweeten_input_mode {
                                            EdostepInputMode::QtrFifths => EdostepInputMode::VMaj3rdsKite,
                                            EdostepInputMode::VMaj3rdsKite => EdostepInputMode::FourthsFull41,
                                            EdostepInputMode::FourthsFull41 => EdostepInputMode::GuitarGrid,
                                            EdostepInputMode::GuitarGrid => EdostepInputMode::QtrFifths,
                                        };
                                        ui_state.apply_sweetener_change(state_mutex.clone(), true, false);
                                    }
                                    Focus::SweetenLookbackMs => {
                                        ui_state.is_editing_sweeten_lookback = true;
                                        ui_state.clear_sweeten_lookback = true;
                                    }
                                    Focus::SweetenInput2 => {
                                        ui_state.is_menu_active = true;
                                        let mut items = vec![MenuItem::item("0. None".to_string(), MenuAction::SelectInput2(None))];
                                        items.extend(ui_state.in_ports.iter().enumerate().map(|(i, name)| {
                                            MenuItem::item(format!("{}. {}", i + 1, name), MenuAction::SelectInput2(Some(i)))
                                        }));
                                        ui_state.menu_state = MenuState::new(vec![MenuItem::group("Select Input 2", items)]);
                                        ui_state.menu_state.down();
                                        let highlight = ui_state.selected_in_2.map_or(0, |idx| idx + 1);
                                        for _ in 0..highlight + 1 {
                                            ui_state.menu_state.down();
                                        }
                                    }
                                    Focus::SweetenInput3 => {
                                        ui_state.is_menu_active = true;
                                        let mut items = vec![MenuItem::item("0. None".to_string(), MenuAction::SelectInput3(None))];
                                        items.extend(ui_state.in_ports.iter().enumerate().map(|(i, name)| {
                                            MenuItem::item(format!("{}. {}", i + 1, name), MenuAction::SelectInput3(Some(i)))
                                        }));
                                        ui_state.menu_state = MenuState::new(vec![MenuItem::group("Select Input 3", items)]);
                                        ui_state.menu_state.down();
                                        let highlight = ui_state.selected_in_3.map_or(0, |idx| idx + 1);
                                        for _ in 0..highlight + 1 {
                                            ui_state.menu_state.down();
                                        }
                                    }
                                    Focus::SweetenHorzOffset2 => {
                                        ui_state.is_editing_sweeten_offset_2 = true;
                                        ui_state.clear_sweeten_offset_2 = true;
                                    }
                                    Focus::SweetenHorzOffset3 => {
                                        ui_state.is_editing_sweeten_offset_3 = true;
                                        ui_state.clear_sweeten_offset_3 = true;
                                    }
                                    Focus::ArpToggle => {
                                        ui_state.arp_enabled = !ui_state.arp_enabled;
                                        ui_state.apply_arp_change(state_mutex.clone());
                                        let status = if ui_state.arp_enabled { "ON" } else { "OFF" };
                                        ui_state.logs.push(format!("Arpeggiate {}.", status));
                                    }
                                    Focus::ArpTimingToggle => {
                                        ui_state.arp_timing_mode = match ui_state.arp_timing_mode {
                                            ArpTimingMode::Tempo => ArpTimingMode::Ms,
                                            ArpTimingMode::Ms => ArpTimingMode::Tempo,
                                        };
                                        ui_state.apply_arp_change(state_mutex.clone());
                                    }
                                    Focus::ArpRateValue => {
                                        ui_state.is_editing_arp_rate = true;
                                        ui_state.clear_arp_rate = true;
                                    }
                                    Focus::ArpDivision => {
                                        ui_state.is_editing_arp_division = true;
                                    }
                                    Focus::ArpTriplet => {
                                        ui_state.arp_triplet = !ui_state.arp_triplet;
                                        ui_state.apply_arp_change(state_mutex.clone());
                                    }
                                    Focus::ArpDotted => {
                                        ui_state.arp_dotted = !ui_state.arp_dotted;
                                        ui_state.apply_arp_change(state_mutex.clone());
                                    }
                                    Focus::ArpMode => {
                                        ui_state.is_editing_arp_mode = true;
                                    }
                                    Focus::ArpOctave => {
                                        ui_state.is_editing_arp_octave = true;
                                        ui_state.clear_arp_octave = true;
                                    }
                                    Focus::LatchToggle => {
                                        ui_state.latch_enabled = !ui_state.latch_enabled;
                                        set_latch_enabled(&mut state_mutex.lock().unwrap(), ui_state.latch_enabled);
                                        let status = if ui_state.latch_enabled { "ON" } else { "OFF" };
                                        ui_state.logs.push(format!("Latch {}.", status));
                                    }
                                    Focus::Channel(i) => { let mut s = state_mutex.lock().unwrap(); if s.is_mpe && i == 0 { ui_state.logs.push("Channel 1 is MPE Master (cannot disable).".to_string()); } else { s.channel_enabled[i] = !s.channel_enabled[i]; } }
                                    Focus::Notepad => { ui_state.is_typing_in_notepad = true; ui_state.logs.push("Entered Notepad. Press Esc to exit. Press Tab to switch files.".to_string()); }
                                    Focus::CommandInput => {
                                        let cmd = ui_state.input.trim().to_string(); ui_state.input.clear();
                                        if cmd == "q" { return Ok(UiAction::Quit); }
                                        if update_tuning(state_mutex.clone(), &cmd) {
                                            ui_state.active_tuning_mode = "equal_division".to_string();
                                            ui_state.logs.push(format!("Preset {} loaded.", cmd));
                                        } else {
                                            ui_state.logs.push(format!("Unknown command: {}", cmd));
                                        }
                                    }
                                }
                            }
                            KeyCode::Char('+') | KeyCode::Char('=') if ui_state.focus == Focus::SweetenStrength => {
                                ui_state.sweeten_strength = ui_state.sweeten_strength.saturating_add(5).min(100);
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Char('-') if ui_state.focus == Focus::SweetenStrength => {
                                ui_state.sweeten_strength = ui_state.sweeten_strength.saturating_sub(5);
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Char('+') | KeyCode::Char('=') if ui_state.focus == Focus::SweetenOddLimit => {
                                ui_state.sweeten_odd_limit =
                                    sanitize_odd_limit(ui_state.sweeten_odd_limit.saturating_add(2))
                                        .min(MAX_ODD_LIMIT);
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Char('-') if ui_state.focus == Focus::SweetenOddLimit => {
                                ui_state.sweeten_odd_limit =
                                    sanitize_odd_limit(ui_state.sweeten_odd_limit.saturating_sub(2).max(MIN_ODD_LIMIT));
                                ui_state.apply_sweetener_change(state_mutex.clone(), false, false);
                            }
                            KeyCode::Char('+') | KeyCode::Char('=') if ui_state.focus == Focus::ArpDivision => {
                                ui_state.arp_division = ui_state.arp_division.step(1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Char('-') if ui_state.focus == Focus::ArpDivision => {
                                ui_state.arp_division = ui_state.arp_division.step(-1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Char('+') | KeyCode::Char('=') if ui_state.focus == Focus::ArpMode => {
                                ui_state.arp_mode = ui_state.arp_mode.step(1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Char('-') if ui_state.focus == Focus::ArpMode => {
                                ui_state.arp_mode = ui_state.arp_mode.step(-1);
                                ui_state.apply_arp_change(state_mutex.clone());
                            }
                            KeyCode::Char(c) => { if ui_state.focus == Focus::CommandInput { ui_state.input.push(c); } }
                            KeyCode::Backspace if ui_state.focus == Focus::CommandInput => { ui_state.input.pop(); }
                            _ => {}
                        }
                    }
            }
        } else {
            let mut s = state_mutex.lock().unwrap();
            if s.input_flash > 0 { s.input_flash -= 1; }
            for f in &mut s.output_flash { if *f > 0 { *f -= 1; } }
        }
    }
}