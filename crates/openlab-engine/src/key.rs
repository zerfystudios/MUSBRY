use crate::{PitchRegion, Scale};

/// An estimated tonic (C = 0) and mode from monophonic pitch regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VocalKey {
    pub root: u8,
    pub scale: Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VocalKeyEstimate {
    pub primary: VocalKey,
    pub alternate: Option<VocalKey>,
    pub tentative: bool,
}

pub(crate) const MAJOR: [f64; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
pub(crate) const MINOR: [f64; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

pub(crate) fn estimate(regions: &[PitchRegion], rate: u32) -> Option<VocalKeyEstimate> {
    let mut classes = [0.0_f64; 12];
    let mut first = None;
    let mut last = None;
    let mut seconds = 0.;
    for r in regions {
        let duration = r.end.saturating_sub(r.start) as f64 / f64::from(rate);
        if duration < 0.025 {
            continue;
        }
        let note = r.midi.round() as i32;
        let class = note.rem_euclid(12) as usize;
        let error = f64::from((r.midi - note as f32).abs());
        // Keep an extended vowel from outweighing the rest of the phrase.
        classes[class] += duration.min(0.75) * (1.0 - error);
        seconds += duration;
        first.get_or_insert(class);
        last = Some(class);
    }
    let first = first?;
    let last = last?;
    let mass: f64 = classes.iter().sum();
    let distinct = classes.iter().filter(|&&w| w >= mass * 0.045).count();
    if seconds < 0.16 || distinct < 2 {
        return None;
    }

    let mean = mass / 12.0;
    let variance = classes.iter().map(|w| (w - mean).powi(2)).sum::<f64>();
    if variance < 1e-9 {
        return None;
    }
    let mut candidates = Vec::with_capacity(24);
    for (scale, profile, third) in [(Scale::Major, MAJOR, 4), (Scale::Minor, MINOR, 3)] {
        let profile_mean = profile.iter().sum::<f64>() / 12.0;
        let centered = profile.map(|v| v - profile_mean);
        let denominator = (centered.iter().map(|x| x * x).sum::<f64>() * variance).sqrt();
        for root in 0..12 {
            let weight = |interval| classes[(root + interval) % 12];
            let correlation = centered
                .iter()
                .enumerate()
                .map(|(i, x)| (weight(i) - mean) * x)
                .sum::<f64>()
                / denominator;
            let fit = scale
                .intervals()
                .iter()
                .map(|&i| weight(i as usize))
                .sum::<f64>()
                / mass;
            // Phrase endings help separate relative keys with the same pitch classes.
            let edge =
                (if last == root { 0.19 } else { 0.0 }) + (if first == root { 0.075 } else { 0.0 });
            let score = correlation + 0.85 * fit + edge;
            let supported =
                fit >= 0.83 && weight(0) >= mass * 0.05 && weight(third) >= mass * 0.045;
            candidates.push((
                score,
                fit,
                supported,
                VocalKey {
                    root: root as u8,
                    scale,
                },
            ));
        }
    }
    candidates.retain(|&(_, fit, _, _)| fit >= 0.72);
    candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
    let &(score, _, supported, primary) = candidates.first()?;
    let margin = candidates
        .get(1)
        .map_or(f64::INFINITY, |next| score - next.0);
    let tentative = distinct < 4 || seconds < 0.65 || !supported || margin < 0.085;
    let alternate = tentative
        .then(|| {
            candidates
                .iter()
                .skip(1)
                .find(|&&(other_score, _, _, _)| score - other_score <= 0.26)
                .map(|entry| entry.3)
        })
        .flatten();
    Some(VocalKeyEstimate {
        primary,
        alternate,
        tentative,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn phrase(notes: &[(i32, u64)], transpose: i32) -> Vec<PitchRegion> {
        let mut start = 0;
        notes
            .iter()
            .map(|&(midi, ms)| {
                let end = start + 48 * ms;
                let note = PitchRegion {
                    start,
                    end,
                    midi: (midi + transpose) as f32 - 0.17,
                };
                start = end + 1500;
                note
            })
            .collect()
    }

    #[test]
    fn detects_transposed_major_and_minor_cadences() {
        let major = [
            (60, 280),
            (62, 180),
            (64, 260),
            (65, 165),
            (67, 240),
            (69, 130),
            (65, 150),
            (64, 160),
            (62, 170),
            (67, 200),
            (71, 125),
            (60, 580),
        ];
        let minor = [
            (69, 300),
            (71, 150),
            (72, 240),
            (74, 170),
            (76, 260),
            (77, 120),
            (76, 180),
            (74, 160),
            (72, 130),
            (71, 160),
            (67, 90),
            (69, 610),
        ];
        for step in 0..12 {
            assert_eq!(
                estimate(&phrase(&major, step), 48_000)
                    .filter(|r| !r.tentative)
                    .map(|r| r.primary),
                Some(VocalKey {
                    root: step as u8,
                    scale: Scale::Major
                })
            );
            assert_eq!(
                estimate(&phrase(&minor, step), 48_000)
                    .filter(|r| !r.tentative)
                    .map(|r| r.primary),
                Some(VocalKey {
                    root: ((9 + step) % 12) as u8,
                    scale: Scale::Minor
                })
            );
        }
    }

    #[test]
    fn suggests_a_tentative_key_for_sparse_tonal_lines() {
        let result = estimate(&phrase(&[(69, 600), (64, 400)], 0), 48_000).unwrap();
        assert!(result.tentative);
        assert!(result.alternate.is_some_and(|alt| alt != result.primary));
        let k = result.primary;
        assert_eq!(k.scale.target(k.root, 69.), 69.);
        assert_eq!(k.scale.target(k.root, 64.), 64.);
    }

    #[test]
    fn declines_silence_single_pitch_and_chromatic_passages() {
        assert_eq!(estimate(&[], 48_000), None);
        assert_eq!(
            estimate(&phrase(&[(60, 600), (72, 200), (60, 600)], 0), 48_000),
            None
        );
        let chromatic: Vec<_> = (60..72).map(|midi| (midi, 140)).collect();
        assert_eq!(estimate(&phrase(&chromatic, 0), 48_000), None);
    }
}
