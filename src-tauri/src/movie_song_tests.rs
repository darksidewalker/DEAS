use super::*;

/// Clicks at `bpm` with a deep one every fourth beat, over a pad that changes at `turn` seconds.
fn song(bpm: f64, seconds: f64, first: f64, turn: f64) -> Vec<f32> {
    let n = (seconds * RATE as f64) as usize;
    let mut out: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let hz = if f64::from(t) < turn { 330.0 } else { 1250.0 };
            0.05 * (2.0 * std::f32::consts::PI * hz * t).sin()
        })
        .collect();
    let beat = 60.0 / bpm;
    let mut k = 0;
    while first + k as f64 * beat < seconds {
        let from = ((first + k as f64 * beat) * RATE as f64) as usize;
        let hz = if k % 4 == 0 { 70.0 } else { 900.0 };
        for i in 0..900 {
            if let Some(s) = out.get_mut(from + i) {
                let t = i as f32 / RATE as f32;
                *s += 0.8 * (-t * 60.0).exp() * (2.0 * std::f32::consts::PI * hz * t).sin();
            }
        }
        k += 1;
    }
    out
}

#[test]
fn finds_the_tempo_the_bars_and_where_the_song_turns() {
    for (bpm, first) in [(120.0, 0.3), (92.0, 0.75), (140.0, 0.1)] {
        let bar = 240.0 / bpm;
        let turn = first + 8.0 * bar;
        let m = analyse(&song(bpm, first + 16.0 * bar, first, turn));
        let found = m.bpm.unwrap();
        assert!((found - bpm).abs() < 1.0, "{bpm}: {found}");
        for b in &m.bars[1..] {
            let off = ((b.at - first) / bar).fract();
            let off = off.min(1.0 - off) * bar;
            assert!(off < 0.04, "{bpm}: bar at {} is {off} s off", b.at);
        }
        let turning = m
            .bars
            .iter()
            .max_by(|a, b| a.change.total_cmp(&b.change))
            .unwrap();
        assert!(
            (turning.at - turn).abs() < 0.05,
            "{bpm}: {turning:?} not at {turn}"
        );
        assert_eq!(turning.change, 1.0);
    }
}

#[test]
fn a_sound_without_a_pulse_has_no_beats() {
    let hum: Vec<f32> = (0..RATE * 20)
        .map(|i| 0.2 * (2.0 * std::f32::consts::PI * 220.0 * i as f32 / RATE as f32).sin())
        .collect();
    let m = analyse(&hum);
    assert_eq!((m.bpm, m.beats.len(), m.bars.len()), (None, 0, 0));
    assert_eq!(m.seconds, 20.0);
    assert_eq!(analyse(&vec![0.0; RATE * 5]).bpm, None, "silence");
}

#[test]
fn only_a_music_file_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let text = dir.path().join("song.txt");
    std::fs::write(&text, "no").unwrap();
    assert_eq!(song_map(&text).unwrap_err(), "MOVIE_MIX_MUSIC");
    assert_eq!(
        song_map(Path::new("song.mp3")).unwrap_err(),
        "MOVIE_MIX_MUSIC"
    );
}

#[test]
#[ignore = "prints the map of the song in DEAS_SONG"]
fn dump_song_map() {
    let path = std::env::var("DEAS_SONG").unwrap();
    println!(
        "MAP{}",
        serde_json::to_string(&song_map(Path::new(&path)).unwrap()).unwrap()
    );
}
