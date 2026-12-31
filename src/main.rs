mod arp;
mod midi;
mod sweetener;
mod tuning;
mod ui;

use midir::{MidiInput, MidiOutput};
use std::error::Error;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use crossterm::{execute, terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen}};
use ratatui::{backend::CrosstermBackend, Terminal};
use ratatui::widgets::{Block, Borders}; // Added for default text area block formatting

use midi::{
    MidiState, NUM_INPUTS, arp_tick, process_midi_from_input, release_input_voices,
    send_mpe_configuration,
};
use ui::{UiState, UiAction, run_tui};
use tuning::update_tuning;

fn main() -> Result<(), Box<dyn Error>> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let arp_notify = Arc::new(Condvar::new());
    let arp_stop = Arc::new(AtomicBool::new(false));
    let state = Arc::new(Mutex::new(MidiState {
        arp_notify: Some(arp_notify.clone()),
        ..MidiState::default()
    }));
    update_tuning(state.clone(), "1");

    let arp_state = state.clone();
    let arp_cv = arp_notify.clone();
    let arp_stop_flag = arp_stop.clone();
    let arp_handle = thread::spawn(move || {
        let wait_lock = Mutex::new(());
        let mut guard = wait_lock.lock().unwrap();
        while !arp_stop_flag.load(Ordering::Relaxed) {
            let next_wait = {
                let mut s = arp_state.lock().unwrap();
                arp_tick(&mut s, Instant::now())
            };
            let sleep_for = next_wait
                .map(|d| d.min(Duration::from_millis(5)))
                .unwrap_or(Duration::from_millis(20));
            let (g, _) = arp_cv.wait_timeout(guard, sleep_for).unwrap();
            guard = g;
        }
    });

    // --- PRE-CONFIGURE THE NOTEPAD TEXTAREAS ---
    let mut scl_textarea = ratatui_textarea::TextArea::default();
    scl_textarea.set_block(Block::default().borders(Borders::TOP));
    scl_textarea.insert_str("  12 EDO\n12\n!\n100.0\n200.0\n300.0\n"); 

    let mut kbm_textarea = ratatui_textarea::TextArea::default();
    kbm_textarea.set_block(Block::default().borders(Borders::TOP));
    kbm_textarea.insert_str("! Template for a keyboard mapping\nSize of map:\n12\n...\n");

let mut ui_state = UiState::default();

    let mut active_in_conns: [Option<midir::MidiInputConnection<()>>; NUM_INPUTS] = [None, None, None];

    loop {
        let port_scanner = MidiInput::new("Poly Router Input Scan")?;
        let midi_out = MidiOutput::new("Poly Router Output")?;

        ui_state.in_ports = port_scanner
            .ports()
            .iter()
            .map(|p| port_scanner.port_name(p).unwrap_or_default())
            .collect();
        ui_state.out_ports = midi_out
            .ports()
            .iter()
            .map(|p| midi_out.port_name(p).unwrap_or_default())
            .collect();

        let selected_inputs: [Option<usize>; NUM_INPUTS] = [
            if !ui_state.in_ports.is_empty() && ui_state.selected_in < ui_state.in_ports.len() {
                Some(ui_state.selected_in)
            } else {
                None
            },
            ui_state
                .selected_in_2
                .filter(|&idx| idx < ui_state.in_ports.len()),
            ui_state
                .selected_in_3
                .filter(|&idx| idx < ui_state.in_ports.len()),
        ];

        for (slot, port_opt) in selected_inputs.iter().enumerate() {
            if active_in_conns[slot].is_none()
                && let Some(port_idx) = *port_opt
            {
                let midi_in = MidiInput::new(&format!("Poly Router Input {}", slot + 1))?;
                let ports = midi_in.ports();
                if let Some(port) = ports.get(port_idx) {
                    let state_for_callback = state.clone();
                    let conn_name = format!("router-in-{}", slot + 1);
                    active_in_conns[slot] = Some(midi_in.connect(
                        port,
                        &conn_name,
                        move |_, message, _| {
                            process_midi_from_input(
                                slot,
                                message,
                                &mut state_for_callback.lock().unwrap(),
                            );
                        },
                        (),
                    )?);
                }
            }
        }

        if state.lock().unwrap().out_conn.is_none() && !ui_state.out_ports.is_empty() && ui_state.selected_out < ui_state.out_ports.len() {
            let port = &midi_out.ports()[ui_state.selected_out];
            let mut out_conn = midi_out.connect(port, "router-out")?;
            
            if state.lock().unwrap().is_mpe { send_mpe_configuration(&mut out_conn, 15); }
            state.lock().unwrap().out_conn = Some(out_conn);
        }

        let action = run_tui(&mut terminal, &mut ui_state, state.clone())?;

        match action {
            UiAction::Quit => break,
            UiAction::ChangeInput(idx) => {
                release_input_voices(0, &mut state.lock().unwrap());
                ui_state.selected_in = idx;
                active_in_conns[0] = None;
            }
            UiAction::ChangeExtraInput(slot, port_opt) => {
                if slot > 0 && slot < NUM_INPUTS {
                    release_input_voices(slot, &mut state.lock().unwrap());
                    if slot == 1 {
                        ui_state.selected_in_2 = port_opt;
                    } else if slot == 2 {
                        ui_state.selected_in_3 = port_opt;
                    }
                    active_in_conns[slot] = None;
                }
            }
            UiAction::ChangeOutput(idx) => {
                ui_state.selected_out = idx;
                state.lock().unwrap().out_conn = None;
            }
            UiAction::RefreshConnections => {
                let mut s = state.lock().unwrap();
                for (slot, conn) in active_in_conns.iter_mut().enumerate() {
                    release_input_voices(slot, &mut s);
                    *conn = None;
                }
                s.out_conn = None;
            }
        }
    }

    arp_stop.store(true, Ordering::Relaxed);
    arp_notify.notify_all();
    let _ = arp_handle.join();

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    Ok(())
}