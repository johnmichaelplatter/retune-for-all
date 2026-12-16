use serde::{Deserialize, Serialize};

pub const EDO: usize = 41;
pub const MAX_INTEGER_LIMIT: usize = 81;
#[allow(dead_code)]
pub const EDO_FIFTH: usize = 24; // round(41 * log2(3/2))
#[allow(dead_code)]
pub const EDO_THIRD: usize = 13; // round(41 * log2(5/4))
#[allow(dead_code)]
pub const EDO_COMMA: usize = 1; // 4 * 24 - 2 * 41 - 13
pub const MEANTONE_FIFTH: usize = 23; // 24 - 1 (v5; complement is 18 = ^4)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CenteringMethod {
    MinMax,
    ZeroSum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SweetenScaling {
    /// Clamps each voice's cents to ±(max_abs_correction * strength)
    Clamp,
    /// Linearly scales all corrections by strength (0.0..=1.0)
    Linear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdostepInputMode {
    /// Quarter-Fifths 41-EDO grid preset (horiz_step 6, capo 4, open_strings 4..-3)
    #[serde(alias = "QuarterFifth")]
    QtrFifths,
    /// vMaj3rds Kite Guitar 41-EDO grid preset (horiz_step 2, capo 0, open_strings 13..-78)
    #[serde(alias = "KiteGuitar")]
    VMaj3rdsKite,
    /// 4ths Full 41-EDO grid preset (horiz_step 1, capo 0, open_strings 53..-66)
    #[serde(alias = "Linear41")]
    FourthsFull41,
    /// Uses the user's 41-EDO Guitar Grid panel settings
    #[serde(alias = "QuantizeCurrentTuning")]
    GuitarGrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordMatchKind {
    Empty,
    Monad,
    PureDyadic,
    Exception,
    Harmonic,
    Subharmonic,
    TemperedComma,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SweetenerConfig {
    pub strength: f32,
    pub centering: CenteringMethod,
    pub scaling: SweetenScaling,
    pub temper_meantone: bool,
    pub odd_limit: u8,
    pub lookback_ms: u64,
    pub input_mode: EdostepInputMode,
    pub ref_midi: u8,
    pub ref_hz: f32,
}

impl Default for SweetenerConfig {
    fn default() -> Self {
        Self {
            strength: 1.0,
            centering: CenteringMethod::MinMax,
            scaling: SweetenScaling::Clamp,
            temper_meantone: true,
            odd_limit: 21,
            lookback_ms: 100,
            input_mode: EdostepInputMode::QtrFifths,
            ref_midi: 69,
            ref_hz: 440.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SweetenResult {
    pub class_cents: [f32; EDO],
    #[allow(dead_code)]
    pub kind: ChordMatchKind,
    pub summary: String,
    #[allow(dead_code)]
    pub max_abs_cents: f32,
}

#[derive(Debug, Clone)]
struct ExceptionChord {
    name: &'static str,
    steps: Vec<u8>,
    note_corrs: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct SweetenerTables {
    odd_limit: u8,
    num_harmonics: usize,
    correction: [f64; MAX_INTEGER_LIMIT + 1],
    dyad: [f64; EDO],
    dyad_meantone: [f64; EDO],
    exceptions: Vec<ExceptionChord>,
    harmonics: Vec<Vec<u8>>,
    subharmonics: Vec<Vec<u8>>,
}

const DYAD_RATIOS: [(usize, usize); 20] = [
    (64, 63), //  1: ^1
    (28, 27), //  2: vm2
    (21, 20), //  3: m2
    (16, 15), //  4: ^m2
    (12, 11), //  5: ~2
    (10, 9),  //  6: vM2
    (9, 8),   //  7: M2
    (8, 7),   //  8: ^M2
    (7, 6),   //  9: vm3
    (32, 27), // 10: m3
    (6, 5),   // 11: ^m3
    (11, 9),  // 12: ~3
    (5, 4),   // 13: vM3
    (81, 64), // 14: M3
    (9, 7),   // 15: ^M3
    (21, 16), // 16: v4
    (4, 3),   // 17: P4
    (27, 20), // 18: ^4
    (11, 8),  // 19: ~4
    (7, 5),   // 20: d5
];

pub const MIN_ODD_LIMIT: u8 = 1;
pub const MAX_ODD_LIMIT: u8 = 67;

pub fn sanitize_odd_limit(odd_limit: u8) -> u8 {
    let clamped = odd_limit.clamp(MIN_ODD_LIMIT, MAX_ODD_LIMIT);
    if clamped.is_multiple_of(2) {
        clamped - 1
    } else {
        clamped
    }
}

fn count_factors_of_3(mut n: usize) -> usize {
    let mut count = 0;
    while n > 0 && n.is_multiple_of(3) {
        count += 1;
        n /= 3;
    }
    count
}

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

fn strip_twos(mut x: usize) -> usize {
    while x > 0 && x.is_multiple_of(2) {
        x /= 2;
    }
    x
}

fn format_ratio_list(nums: &[usize]) -> String {
    nums.iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(":")
}

fn center_chord(corrs: &mut [f64], method: CenteringMethod) -> f64 {
    if corrs.is_empty() {
        return 0.0;
    }
    let dev = match method {
        CenteringMethod::MinMax => {
            let mut min_v = corrs[0];
            let mut max_v = corrs[0];
            for &v in &corrs[1..] {
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
            0.5 * (min_v + max_v)
        }
        CenteringMethod::ZeroSum => corrs.iter().sum::<f64>() / corrs.len() as f64,
    };
    let mut max_abs = 0.0_f64;
    for v in corrs.iter_mut() {
        *v -= dev;
        max_abs = max_abs.max(v.abs());
    }
    max_abs
}

fn apply_strength(corrs: &mut [f64], max_abs: f64, strength: f32, scaling: SweetenScaling) -> f32 {
    let s = (strength as f64).clamp(0.0, 1.0);
    if s == 0.0 {
        corrs.fill(0.0);
        return 0.0;
    }
    let mut peak = 0.0_f64;
    match scaling {
        SweetenScaling::Clamp => {
            let ceiling = max_abs * s;
            for v in corrs.iter_mut() {
                *v = v.clamp(-ceiling, ceiling);
                peak = peak.max(v.abs());
            }
        }
        SweetenScaling::Linear => {
            for v in corrs.iter_mut() {
                *v *= s;
                peak = peak.max(v.abs());
            }
        }
    }
    peak as f32
}

fn build_exception_chord(
    name: &'static str,
    steps: &[u8],
    ratios: &[(usize, usize)],
    correction: &[f64; MAX_INTEGER_LIMIT + 1],
) -> ExceptionChord {
    let mut note_corrs = vec![0.0; steps.len()];
    for k in 0..steps.len().saturating_sub(1) {
        let (n, d) = ratios[k];
        note_corrs[k + 1] = note_corrs[k] + (correction[n] - correction[d]);
    }
    ExceptionChord {
        name,
        steps: steps.to_vec(),
        note_corrs,
    }
}

fn match_subsequence(row: &[u8], cum_steps: &[u8]) -> Option<Vec<usize>> {
    let mut cols = Vec::with_capacity(cum_steps.len());
    let mut col = 0usize;
    let limit = row.len().saturating_sub(1);
    for &target in cum_steps {
        while col < limit && row[col] < target {
            col += 1;
        }
        if col >= limit || row[col] != target {
            return None;
        }
        cols.push(col);
        col += 1;
    }
    Some(cols)
}

fn reduce_chord_odd_limit(raw: &[usize]) -> (Vec<usize>, usize) {
    let mut g = raw[0];
    for &v in &raw[1..] {
        g = gcd(g, v);
    }
    let reduced: Vec<usize> = raw.iter().map(|&v| v / g).collect();
    let odd_limit = reduced.iter().map(|&v| strip_twos(v)).max().unwrap_or(1);
    (reduced, odd_limit)
}

impl SweetenerTables {
    /// Precompute integer JI corrections, 41-EDO dyad/meantone tables, exception chords,
    /// and harmonic/subharmonic tables for the given `odd_limit`.
    pub fn new(odd_limit: u8) -> Self {
        let odd_limit = sanitize_odd_limit(odd_limit);
        let num_harmonics = (odd_limit as usize).div_ceil(2);

        let mut correction = [0.0_f64; MAX_INTEGER_LIMIT + 1];
        for (i, slot) in correction.iter_mut().enumerate().skip(1) {
            let mut j = 1usize;
            while (i as f64) / (j as f64) > 2.0 {
                j *= 2;
            }
            let raw_steps = (EDO as f64) * ((i as f64) / (j as f64)).log2();
            *slot = (raw_steps - raw_steps.round()) * (1200.0 / EDO as f64);
        }

        let mut dyad = [0.0_f64; EDO];
        let mut dyad_meantone = [0.0_f64; EDO];
        let quarter_comma = 1200.0 * (81.0_f64 / 80.0).log2() / 4.0;

        for (idx, &(n, d)) in DYAD_RATIOS.iter().enumerate() {
            let step = idx + 1;
            let c = correction[n] - correction[d];
            let mt = c
                - (count_factors_of_3(n) as f64) * quarter_comma
                + (count_factors_of_3(d) as f64) * quarter_comma;
            dyad[step] = c;
            dyad_meantone[step] = mt;
            dyad[EDO - step] = -c;
            dyad_meantone[EDO - step] = -mt;
        }

        let exceptions = vec![
            build_exception_chord("vd7no3", &[9, 12, 20], &[(7, 6), (60, 49), (7, 5)], &correction),
            build_exception_chord("vd7no5", &[9, 20, 12], &[(7, 6), (7, 5), (60, 49)], &correction),
            build_exception_chord("^d7no3", &[10, 20, 11], &[(25, 21), (7, 5), (6, 5)], &correction),
            build_exception_chord("^d7no5", &[10, 11, 20], &[(25, 21), (6, 5), (7, 5)], &correction),
            build_exception_chord("Plain minor", &[10, 14, 17], &[(19, 16), (24, 19), (32, 24)], &correction),
            build_exception_chord("vd7", &[9, 11, 9, 12], &[(7, 6), (6, 5), (7, 6), (60, 49)], &correction),
            build_exception_chord("^d7", &[9, 11, 10, 11], &[(7, 6), (6, 5), (25, 21), (6, 5)], &correction),
        ];

        let mut harmonics = vec![vec![0u8; num_harmonics]; num_harmonics];
        let mut subharmonics = vec![vec![0u8; num_harmonics]; num_harmonics];
        for (row, harm_row) in harmonics.iter_mut().enumerate().take(num_harmonics) {
            for (col, harm_slot) in harm_row.iter_mut().enumerate().take(num_harmonics) {
                let mut numer = num_harmonics + row + col + 1;
                if numer > 2 * num_harmonics {
                    numer = 2 * (numer - num_harmonics);
                }
                let step = (EDO as f64 * (numer as f64).log2()).round() as i32
                    - (EDO as f64 * ((num_harmonics + row) as f64).log2()).round() as i32;
                *harm_slot = step as u8;
                let row2 = (row + col + 1) % num_harmonics;
                subharmonics[row2][col] = step as u8;
            }
        }

        Self {
            odd_limit,
            num_harmonics,
            correction,
            dyad,
            dyad_meantone,
            exceptions,
            harmonics,
            subharmonics,
        }
    }

    pub fn odd_limit(&self) -> u8 {
        self.odd_limit
    }

    #[cfg(test)]
    pub fn correction(&self, n: usize) -> f64 {
        self.correction[n]
    }

    #[cfg(test)]
    pub fn dyad(&self, step: usize) -> f64 {
        self.dyad[step % EDO]
    }

    /// Solve per-class cent corrections for the currently active 41-EDO pitch classes.
    pub fn solve(&self, active_classes: &[u8], config: &SweetenerConfig) -> SweetenResult {
        let mut classes: Vec<u8> = active_classes.iter().map(|&c| c % EDO as u8).collect();
        classes.sort_unstable();
        classes.dedup();

        let m = classes.len();
        if m == 0 {
            return SweetenResult {
                class_cents: [0.0; EDO],
                kind: ChordMatchKind::Empty,
                summary: "Idle (41-EDO)".to_string(),
                max_abs_cents: 0.0,
            };
        }
        if m == 1 {
            return SweetenResult {
                class_cents: [0.0; EDO],
                kind: ChordMatchKind::Monad,
                summary: "Monad (±0.0¢)".to_string(),
                max_abs_cents: 0.0,
            };
        }

        let mut chord_steps = Vec::with_capacity(m);
        for i in 0..m {
            let next = classes[(i + 1) % m];
            let curr = classes[i];
            chord_steps.push((next + EDO as u8 - curr) % EDO as u8);
        }

        // Tier 1: Non-standard chord exception table (m == 3 or m == 4)
        if m == 3 || m == 4 {
            let mut best_rot = 0usize;
            for rot in 1..m {
                let mut is_smaller = false;
                for k in 0..m {
                    let a = chord_steps[(k + rot) % m];
                    let b = chord_steps[(k + best_rot) % m];
                    if a != b {
                        is_smaller = a < b;
                        break;
                    }
                }
                if is_smaller {
                    best_rot = rot;
                }
            }
            let rotated: Vec<u8> = (0..m).map(|k| chord_steps[(k + best_rot) % m]).collect();
            if let Some(exc) = self.exceptions.iter().find(|e| e.steps == rotated) {
                let mut corrs = vec![0.0_f64; m];
                for k in 0..m {
                    corrs[(k + best_rot) % m] = exc.note_corrs[k];
                }
                let (class_cents, peak) =
                    finalize_result(&classes, &mut corrs, config);
                return SweetenResult {
                    class_cents,
                    kind: ChordMatchKind::Exception,
                    summary: format!("Exception {} (±{:.1}¢)", exc.name, peak),
                    max_abs_cents: peak,
                };
            }
        }

        // Tier 2: Dyadic JI & Meantone check
        let is_meantone = config.temper_meantone
            && m >= 4
            && (0..m).any(|a| {
                (0..m).any(|b| {
                    a != b && ((classes[b] as usize + EDO - classes[a] as usize) % EDO) == MEANTONE_FIFTH
                })
            });
        let dyad_table = if is_meantone {
            &self.dyad_meantone
        } else {
            &self.dyad
        };

        let mut adj_corr = vec![0.0_f64; m];
        for i in 1..m {
            adj_corr[i] = adj_corr[i - 1] + dyad_table[chord_steps[i - 1] as usize];
        }

        let mut innate_commas = 0usize;
        for a in 0..m {
            for b in (a + 2)..m {
                let span = (classes[b] as usize + EDO - classes[a] as usize) % EDO;
                let expected = dyad_table[span];
                let stacked = adj_corr[b] - adj_corr[a];
                if (stacked - expected).abs() > 1e-4 {
                    innate_commas += 1;
                }
            }
        }

        if !is_meantone && innate_commas == 0 {
            let (class_cents, peak) = finalize_result(&classes, &mut adj_corr, config);
            return SweetenResult {
                class_cents,
                kind: ChordMatchKind::PureDyadic,
                summary: format!("Pure Dyadic (±{:.1}¢)", peak),
                max_abs_cents: peak,
            };
        }

        // Tier 3: (Sub)Harmonic series fallback (m >= 3 and (is_meantone || innate_commas > 0))
        if m >= 3 {
            let mut cum_steps = Vec::with_capacity(m - 1);
            let mut acc = 0u8;
            for &s in &chord_steps[..m - 1] {
                acc += s;
                cum_steps.push(acc);
            }

            let n = self.num_harmonics;
            let mut best_odd_limit = usize::MAX;
            let mut best_is_sub = false;
            let mut best_reduced: Vec<usize> = Vec::new();

            for row in 0..n {
                if let Some(cols) = match_subsequence(&self.harmonics[row], &cum_steps) {
                    let mut raw = Vec::with_capacity(m);
                    raw.push(n + row);
                    for col in cols {
                        let mut numer = n + row + col + 1;
                        if numer > 2 * n {
                            numer = 2 * (numer - n);
                        }
                        raw.push(numer);
                    }
                    let (reduced, odd_lim) = reduce_chord_odd_limit(&raw);
                    if odd_lim < best_odd_limit {
                        best_odd_limit = odd_lim;
                        best_is_sub = false;
                        best_reduced = reduced;
                    }
                }
            }

            for row2 in 0..n {
                if let Some(cols) = match_subsequence(&self.subharmonics[row2], &cum_steps) {
                    let mut raw = Vec::with_capacity(m);
                    let base = n + row2;
                    raw.push(2 * base);
                    for col in cols {
                        let row = (row2 + n - col - 1) % n;
                        let val = n + row;
                        raw.push(if val < base { 2 * val } else { val });
                    }
                    let (reduced, odd_lim) = reduce_chord_odd_limit(&raw);
                    // Strictly `<` so harmonic matches beat subharmonic on odd-limit ties
                    if odd_lim < best_odd_limit {
                        best_odd_limit = odd_lim;
                        best_is_sub = true;
                        best_reduced = reduced;
                    }
                }
            }

            if !best_reduced.is_empty() {
                let mut corrs: Vec<f64> = best_reduced
                    .iter()
                    .map(|&v| {
                        let c = self.correction[strip_twos(v)];
                        if best_is_sub { -c } else { c }
                    })
                    .collect();
                let (class_cents, peak) = finalize_result(&classes, &mut corrs, config);
                let ratios = format_ratio_list(&best_reduced);
                let (kind, label) = if best_is_sub {
                    (ChordMatchKind::Subharmonic, "Subharmonic")
                } else {
                    (ChordMatchKind::Harmonic, "Harmonic")
                };
                return SweetenResult {
                    class_cents,
                    kind,
                    summary: format!("{} {} (±{:.1}¢)", label, ratios, peak),
                    max_abs_cents: peak,
                };
            }
        }

        // Tier 4: General N-note least-squares comma tempering
        let mut corrs = vec![0.0_f64; m];
        for (k, slot) in corrs.iter_mut().enumerate() {
            let mut sum = 0.0_f64;
            for j in 0..m {
                if j != k {
                    let step = (classes[k] as usize + EDO - classes[j] as usize) % EDO;
                    sum += dyad_table[step];
                }
            }
            *slot = sum / m as f64;
        }
        let (class_cents, peak) = finalize_result(&classes, &mut corrs, config);
        let summary = if is_meantone {
            format!("Meantone Tempered (±{:.1}¢)", peak)
        } else {
            format!("Tempered Comma (±{:.1}¢)", peak)
        };
        SweetenResult {
            class_cents,
            kind: ChordMatchKind::TemperedComma,
            summary,
            max_abs_cents: peak,
        }
    }
}

fn finalize_result(
    classes: &[u8],
    corrs: &mut [f64],
    config: &SweetenerConfig,
) -> ([f32; EDO], f32) {
    let max_abs = center_chord(corrs, config.centering);
    let peak = apply_strength(corrs, max_abs, config.strength, config.scaling);
    let mut class_cents = [0.0_f32; EDO];
    for (k, &c) in classes.iter().enumerate() {
        let val = corrs[k] as f32;
        class_cents[c as usize] = if val == 0.0 { 0.0 } else { val };
    }
    (class_cents, peak)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, eps: f64) {
        assert!(
            (a - b).abs() <= eps,
            "expected {a} to be within {eps} of {b} (diff {})",
            (a - b).abs()
        );
    }

    #[test]
    fn table_sanity() {
        let tables = SweetenerTables::new(21);
        assert_eq!(tables.correction(1), 0.0);
        // 41-EDO fifth (24\41 = 702.439¢) is +0.484¢ sharp of 3/2 (701.955¢) -> correction -0.484¢
        approx_eq(tables.correction(3), -0.484, 0.02);
        // 41-EDO major 3rd (13\41 = 380.488¢) is -5.826¢ flat of 5/4 (386.314¢) -> correction +5.826¢
        approx_eq(tables.correction(5), 5.826, 0.02);

        approx_eq(tables.dyad(24), -0.484, 0.02);
        approx_eq(tables.dyad(13), 5.826, 0.02);

        for i in 1..EDO {
            approx_eq(tables.dyad(i), -tables.dyad(EDO - i), 1e-12);
        }
        assert_eq!(tables.dyad(0), 0.0);
    }

    #[test]
    fn pure_harmonic_seventh_4_5_6_7() {
        let tables = SweetenerTables::new(21);
        let cfg = SweetenerConfig {
            centering: CenteringMethod::ZeroSum,
            ..SweetenerConfig::default()
        };
        let res = tables.solve(&[0, 13, 24, 33], &cfg);
        assert_eq!(res.kind, ChordMatchKind::PureDyadic);
        // [4, 5, 6, 7] centered ZeroSum: [-2.08, +3.75, -2.56, +0.89]¢
        approx_eq(res.class_cents[0] as f64, -2.08, 0.15);
        approx_eq(res.class_cents[13] as f64, 3.75, 0.15);
        approx_eq(res.class_cents[24] as f64, -2.56, 0.15);
        approx_eq(res.class_cents[33] as f64, 0.89, 0.15);
    }

    #[test]
    fn exception_chord_priority_and_inversions() {
        let tables = SweetenerTables::new(21);
        let cfg = SweetenerConfig::default();

        // Plain minor [0, 10, 24] -> steps [10, 14, 17] -> 16:19:24
        let res = tables.solve(&[0, 10, 24], &cfg);
        assert_eq!(res.kind, ChordMatchKind::Exception);
        let iv_10 = res.class_cents[10] - res.class_cents[0];
        let expected_19_16 = (tables.correction(19) - tables.correction(16)) as f32;
        approx_eq(iv_10 as f64, expected_19_16 as f64, 0.01);

        // Inverted plain minor [0, 14, 31] -> steps [14, 17, 10]
        let inv = tables.solve(&[0, 14, 31], &cfg);
        assert_eq!(inv.kind, ChordMatchKind::Exception);
        let inv_iv_10 = inv.class_cents[0] - inv.class_cents[31];
        approx_eq(inv_iv_10 as f64, expected_19_16 as f64, 0.01);

        // vd7 [0, 9, 20, 29] -> steps [9, 11, 9, 12] (7-limit, not 17-limit)
        let vd7 = tables.solve(&[0, 9, 20, 29], &cfg);
        assert_eq!(vd7.kind, ChordMatchKind::Exception);
        assert!(vd7.summary.contains("vd7"));
    }

    #[test]
    fn harmonic_and_subharmonic_fallbacks() {
        let tables = SweetenerTables::new(21);
        let cfg = SweetenerConfig::default();

        // 8:10:13 -> steps [13, 16, 12] (has innate comma between 5/4 + 21/16 vs 13/8)
        let harm = tables.solve(&[0, 13, 29], &cfg);
        assert_eq!(harm.kind, ChordMatchKind::Harmonic);
        assert!(harm.summary.contains("8:10:13"), "got {}", harm.summary);

        // 1/13 : 1/10 : 1/8 (13:10:8) -> steps [16, 13, 12] -> classes [0, 16, 29]
        let sub = tables.solve(&[0, 16, 29], &cfg);
        assert_eq!(sub.kind, ChordMatchKind::Subharmonic);
        assert!(sub.summary.contains("13:10:8"), "got {}", sub.summary);
        // Subharmonic inversion property: intervals of sub match negated intervals of harm
        let harm_iv1 = harm.class_cents[13] - harm.class_cents[0];
        let sub_iv2 = sub.class_cents[29] - sub.class_cents[16];
        approx_eq(harm_iv1 as f64, sub_iv2 as f64, 0.01);
    }

    #[test]
    fn meantone_trigger() {
        let tables = SweetenerTables::new(21);
        // 4-note chord containing 23\41: [0, 7, 13, 30] (has 7->30 = 23)
        // and maj6add9 [0, 7, 13, 24, 30] (has 7->30 = 23)
        let cfg_mt = SweetenerConfig {
            temper_meantone: true,
            ..SweetenerConfig::default()
        };
        let cfg_no_mt = SweetenerConfig {
            temper_meantone: false,
            ..SweetenerConfig::default()
        };

        let res_mt_4 = tables.solve(&[0, 7, 13, 30], &cfg_mt);
        let res_no_mt_4 = tables.solve(&[0, 7, 13, 30], &cfg_no_mt);
        assert_eq!(res_mt_4.kind, ChordMatchKind::TemperedComma);
        assert_eq!(res_no_mt_4.kind, ChordMatchKind::PureDyadic);

        let res_mt_5 = tables.solve(&[0, 7, 13, 24, 30], &cfg_mt);
        let res_no_mt_5 = tables.solve(&[0, 7, 13, 24, 30], &cfg_no_mt);
        assert_eq!(res_mt_5.kind, ChordMatchKind::TemperedComma);
        assert_eq!(res_no_mt_5.kind, ChordMatchKind::PureDyadic);
    }

    #[test]
    fn general_n_note_comma_tempering() {
        let tables = SweetenerTables::new(21);
        // Use odd_limit = 3 to force Tier 4 least-squares tempering across N = 3, 4, 5, 6
        let tables_3 = SweetenerTables::new(3);
        let cfg = SweetenerConfig {
            centering: CenteringMethod::ZeroSum,
            ..SweetenerConfig::default()
        };
        // Chords with innate commas (none in exception table, none in 3-odd-limit):
        let chords: [&[u8]; 4] = [
            &[0, 13, 29],               // N = 3
            &[0, 10, 20, 30],           // N = 4
            &[0, 7, 13, 20, 29],        // N = 5
            &[0, 4, 11, 17, 24, 31],    // N = 6
        ];
        for chord in chords {
            let res = tables_3.solve(chord, &cfg);
            assert_eq!(res.kind, ChordMatchKind::TemperedComma);
            let mut sum = 0.0_f64;
            for &c in chord {
                let v = res.class_cents[c as usize] as f64;
                assert!(v.is_finite());
                sum += v;
            }
            approx_eq(sum, 0.0, 1e-3);
        }
        // Also ensure N = 6 works with default 21-odd-limit when no harmonic match exists
        let hex = tables.solve(&[0, 2, 11, 18, 25, 34], &cfg);
        assert!(hex.class_cents.iter().all(|c| c.is_finite()));
    }

    #[test]
    fn odd_limit_controls_harmonic_chord_selection() {
        let cfg = SweetenerConfig::default();
        // 8:10:13 -> classes [0, 13, 29] requires odd_limit >= 13 for Harmonic series matching
        let tables_13 = SweetenerTables::new(13);
        let res_13 = tables_13.solve(&[0, 13, 29], &cfg);
        assert_eq!(res_13.kind, ChordMatchKind::Harmonic);

        let tables_11 = SweetenerTables::new(11);
        let res_11 = tables_11.solve(&[0, 13, 29], &cfg);
        assert_eq!(res_11.kind, ChordMatchKind::TemperedComma);
        assert_ne!(res_13.class_cents, res_11.class_cents);

        // odd_limit = 1 disables harmonic fallback cleanly; odd_limit = 67 works without panic
        let tables_1 = SweetenerTables::new(1);
        assert_eq!(tables_1.odd_limit(), 1);
        assert_eq!(tables_1.solve(&[0, 13, 29], &cfg).kind, ChordMatchKind::TemperedComma);

        let tables_67 = SweetenerTables::new(67);
        assert_eq!(tables_67.odd_limit(), 67);
        let res_67 = tables_67.solve(&[0, 13, 29], &cfg);
        assert_eq!(res_67.kind, ChordMatchKind::Harmonic);
    }

    #[test]
    fn strength_scaling_zero_and_half() {
        let tables = SweetenerTables::new(21);
        let chord = [0, 13, 24, 33];

        for scaling in [SweetenScaling::Clamp, SweetenScaling::Linear] {
            let cfg_zero = SweetenerConfig {
                strength: 0.0,
                scaling,
                ..SweetenerConfig::default()
            };
            let res_zero = tables.solve(&chord, &cfg_zero);
            assert_eq!(res_zero.class_cents, [0.0; EDO]);
        }

        let cfg_full = SweetenerConfig {
            strength: 1.0,
            scaling: SweetenScaling::Linear,
            ..SweetenerConfig::default()
        };
        let cfg_half_lin = SweetenerConfig {
            strength: 0.5,
            scaling: SweetenScaling::Linear,
            ..SweetenerConfig::default()
        };
        let cfg_half_clamp = SweetenerConfig {
            strength: 0.5,
            scaling: SweetenScaling::Clamp,
            ..SweetenerConfig::default()
        };
        let full = tables.solve(&chord, &cfg_full);
        let half_lin = tables.solve(&chord, &cfg_half_lin);
        let half_clamp = tables.solve(&chord, &cfg_half_clamp);
        for &c in &chord {
            let f = full.class_cents[c as usize];
            approx_eq(half_lin.class_cents[c as usize] as f64, (f * 0.5) as f64, 1e-4);
            assert!(half_clamp.class_cents[c as usize].abs() <= full.max_abs_cents * 0.5 + 1e-4);
        }
    }
}
