#![forbid(unsafe_code)]

/// A repeatable, low-level, tapered sweep used only by the explicit loopback diagnostic.
pub fn chirp(sample_rate: u32) -> Vec<f32> {
    let frames = sample_rate as usize / 16;
    (0..frames)
        .map(|frame| {
            let t = frame as f64 / f64::from(sample_rate);
            let fraction = frame as f64 / frames as f64;
            let window = (std::f64::consts::PI * fraction).sin().powi(2);
            let phase = std::f64::consts::TAU * t * (350.0 + 1_600.0 * fraction);
            (0.08 * window * phase.sin()) as f32
        })
        .collect()
}

/// Return the start frame and absolute normalized correlation for the strongest match.
pub fn locate_chirp(recording: &[f32], reference: &[f32]) -> Option<(usize, f64)> {
    if reference.len() < 8 || reference.len() > recording.len() {
        return None;
    }
    let mut best = (0, 0.0);
    let energy = reference.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>();
    for (start, window) in recording.windows(reference.len()).enumerate() {
        let (cross, power) =
            window
                .iter()
                .zip(reference)
                .fold((0.0, 0.0), |(cross, power), (&sample, &target)| {
                    let sample = f64::from(sample);
                    (cross + sample * f64::from(target), power + sample * sample)
                });
        let score = cross.abs() / (power * energy).sqrt();
        if score > best.1 {
            best = (start, score);
        }
    }
    (best.1 >= 0.75).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_delayed_scaled_signal_with_inverted_polarity() {
        let signal = chirp(8_000);
        let mut samples = vec![0.0; 197];
        samples.extend(signal.iter().map(|s| s * -0.4));
        samples.extend([0.0; 81]);
        let (frame, score) = locate_chirp(&samples, &signal).unwrap();
        assert_eq!(frame, 197);
        assert!(score > 0.9999);
        assert!(locate_chirp(&[0.0; 550], &signal).is_none());
    }
}
