use super::*;

#[test]
fn tick_counts_follow_every_point_and_master_preserves_choices() {
    let mut s = Settings {
        slider: false,
        ..enabled()
    };
    assert!(!s.allows(Cue::Slider));
    assert!(s.allows(Cue::Open));
    s.enabled = false;
    for cue in CUES {
        assert!(!s.allows(cue))
    }
    s.enabled = true;
    assert!(!s.allows(Cue::Slider));
    let mut notes = vec![];
    schedule(&mut notes, Cue::Slider, 5);
    assert_eq!(notes.len(), 5);
    schedule(&mut notes, Cue::Slider, 2);
    assert_eq!(notes.len(), 7);
}

#[test]
fn rapid_slider_sweep_finishes_in_two_blocks_without_clipping() {
    let mut notes = vec![];
    schedule(&mut notes, Cue::Slider, 100);
    assert_eq!(notes.len(), 100);
    let mut data = [0i16; BLOCK];
    for _ in 0..2 {
        render(&mut notes, &mut data);
        assert!(data.iter().any(|&x| x != 0));
        assert!(data.iter().all(|&x| x.unsigned_abs() < 32767));
    }
    assert!(notes.is_empty());
    schedule(&mut notes, Cue::Slider, 1);
    let mut feedback = Feedback::default();
    feedback.configure(Settings::default());
    feedback.next_block().unwrap().schedule(&mut notes);
    render(&mut notes, &mut data);
    assert_eq!(data, [0i16; BLOCK]);
}

fn enabled() -> Settings {
    Settings {
        enabled: true,
        open: true,
        close: true,
        selection: true,
        slider: true,
    }
}

#[test]
fn a_reversal_schedules_seven_distinct_starts_in_the_same_block() {
    let mut feedback = Feedback::default();
    assert!(!feedback.enqueue(Cue::Open, 1));
    feedback.configure(enabled());
    assert!(!feedback.enqueue(Cue::Slider, 0));
    assert!(feedback.enqueue(Cue::Slider, 5));
    assert!(feedback.enqueue(Cue::Slider, 2));
    let mut notes = Vec::new();
    feedback.next_block().unwrap().schedule(&mut notes);
    assert_eq!(notes.len(), 7);
    assert!(notes.windows(2).all(|pair| pair[0].age > pair[1].age));
    assert!(feedback.idle());
    for _ in 0..2 {
        render(&mut notes, &mut [0; BLOCK]);
    }
    assert!(notes.is_empty());
}

#[test]
fn muting_between_blocks_cancels_old_starts_and_tails_only() {
    let mut feedback = Feedback::default();
    feedback.configure(enabled());
    let mut notes = Vec::new();
    for cue in CUES {
        assert!(feedback.enqueue(cue, 1));
    }
    feedback.next_block().unwrap().schedule(&mut notes);
    assert_eq!(notes.len(), 4);
    assert!(feedback.enqueue(Cue::Slider, 8));
    feedback.configure(Settings {
        slider: false,
        ..enabled()
    });
    assert!(!feedback.enqueue(Cue::Slider, 1));
    feedback.configure(enabled());
    assert!(feedback.enqueue(Cue::Slider, 2));
    feedback.next_block().unwrap().schedule(&mut notes);
    assert_eq!(notes.len(), 5);
    assert_eq!(notes.iter().filter(|n| n.cue == Cue::Slider).count(), 2);
    assert!(feedback.enqueue(Cue::Open, 1));
    feedback.configure(Settings {
        enabled: false,
        ..enabled()
    });
    feedback.configure(enabled());
    feedback.next_block().unwrap().schedule(&mut notes);
    assert!(notes.is_empty());
    assert!(feedback.idle());
}

#[test]
fn changed_route_leaves_new_starts_for_the_next_output() {
    let mut feedback = Feedback::default();
    feedback.configure(enabled());
    feedback.enqueue(Cue::Selection, 1);
    feedback.change_device();
    assert!(feedback.idle());
    feedback.enqueue(Cue::Close, 1);
    assert!(feedback.next_block().is_none());
    feedback.reopen = false;
    let mut notes = Vec::new();
    feedback.next_block().unwrap().schedule(&mut notes);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].cue, Cue::Close);
}

#[test]
fn blocked_output_does_not_accumulate_unbounded_work() {
    let mut feedback = Feedback::default();
    feedback.configure(enabled());
    for _ in 0..10_000 {
        feedback.enqueue(Cue::Slider, 100);
    }
    let mut notes = Vec::new();
    feedback.next_block().unwrap().schedule(&mut notes);
    assert!(notes.len() <= BLOCK);
    let starts: usize = notes
        .iter()
        .map(|n| (n.gain / 0.031).round() as usize)
        .sum();
    assert_eq!(starts, 1_000_000);
    for _ in 0..2 {
        render(&mut notes, &mut [0; BLOCK]);
    }
    assert!(notes.is_empty());
}

#[test]
fn slider_bursts_stay_quiet_after_an_output_stall() {
    for count in [1, 7, 100, 200, 480, 1_000_000] {
        let mut notes = Vec::new();
        schedule(&mut notes, Cue::Slider, count);
        let mut peak = 0;
        for _ in 0..2 {
            let mut samples = [0; BLOCK];
            render(&mut notes, &mut samples);
            peak = peak.max(samples.iter().map(|s| s.unsigned_abs()).max().unwrap());
        }
        eprintln!("{count} slider ticks, peak {peak} of {}", i16::MAX);
        assert!((1..=5243).contains(&peak));
    }
}

#[test]
#[ignore = "Requires a Windows playback endpoint. Submits only silent PCM."]
fn winmm_silent_output_round_trip() {
    for _ in 0..2 {
        let output = Output::open().expect("Default playback output");
        let mut buffers = [Buffer::new(), Buffer::new()];
        let sent = buffers.iter_mut().all(|b| b.submit(output.device));
        let mut complete = false;
        if sent {
            for _ in 0..4 {
                if buffers.iter_mut().all(|b| b.reclaim(output.device)) {
                    complete = true;
                    break;
                }
                if !output.wait() {
                    break;
                }
            }
        }
        output.reset(buffers);
        assert!(
            sent && complete,
            "WinMM did not return the two silent buffers"
        );
    }
}
