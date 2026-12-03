mod audio;
mod visual;
use audio::{Player, Track};
use macroquad::prelude::*;
use visual::{Mapping, Visual};
#[macroquad::main("RacingMusicViz")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--cannon-check") {
        let path = args.get(2).expect("audio path");
        let output = args.get(3).expect("output png");
        let delay: f32 = args
            .get(4)
            .map(|s| s.parse().expect("capture delay"))
            .unwrap_or(0.25);
        let track = Track::load(std::path::Path::new(path)).expect("decode");
        let mapping = Mapping::load();
        let mut visual = Visual::default();
        visual.set_track(&track.title, track.duration());
        visual.set_beat(track.bpm, track.confidence, 0.0);
        visual.draw(0, 0.0, &mapping, 1.0, 0);
        next_frame().await;
        let mut previous = 0.0f32;
        let mut found = None;
        for frame in 1..(track.duration() * 60.0) as usize {
            let pos = frame as f32 / 60.0;
            let mut feature = track.at(pos);
            feature.transient = false;
            if let Some(event) = track.onset_between(previous, pos) {
                feature.transient = true;
                feature.timestamp = event;
            }
            visual.update(&feature, 1.0 / 60.0, &mapping);
            previous = pos;
            if let Some(event) = visual.cannon_event_time() {
                if pos >= event + delay {
                    found = Some((event, pos));
                    break;
                }
            }
        }
        let (event, pos) = found.expect("no significant cannon event detected");
        println!("cannon onset={event:.3}s capture={pos:.3}s");
        for _ in 0..3 {
            visual.draw(0, pos, &mapping, 1.0, 0);
            next_frame().await;
        }
        visual.draw(0, pos, &mapping, 1.0, 0);
        get_screen_data().export_png(output);
        return;
    }
    if args.get(1).map(String::as_str) == Some("--depth-audit") {
        let visual = Visual::default();
        for _ in 0..2 {
            visual.draw_depth_audit();
            next_frame().await;
        }
        visual.draw_depth_audit();
        get_screen_data().export_png("docs/qa/screenshots/depth-audit.png");
        return;
    }
    if args.get(1).map(String::as_str) == Some("--capture") {
        let scene: usize = args.get(2).expect("scene").parse().expect("scene number");
        let seconds: f32 = args.get(3).expect("seconds").parse().expect("timestamp");
        let output = args.get(4).expect("output png");
        let mut visual = Visual::default();
        let feature = if let Some(path) = args.get(5) {
            let track = Track::load(std::path::Path::new(path)).expect("decode");
            let feature = track.at(seconds);
            visual.set_track(&track.title, track.duration());
            visual.set_beat(track.bpm, track.confidence, 0.0);
            feature
        } else {
            Default::default()
        };
        let mapping = Mapping::load();
        for _ in 0..90 {
            visual.update(&feature, 1.0 / 60.0, &mapping);
        }
        for _ in 0..3 {
            visual.draw(scene, seconds, &mapping, 1.0, 0);
            next_frame().await;
        }
        visual.draw(scene, seconds, &mapping, 1.0, 0);
        get_screen_data().export_png(output);
        return;
    }
    if args.get(1).map(String::as_str) == Some("--loopback-check") {
        use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        use std::sync::{
            Arc,
            atomic::{AtomicU32, Ordering},
        };
        let device = rodio::cpal::default_host()
            .default_output_device()
            .expect("default output");
        let format = device.default_output_config().expect("output config");
        println!(
            "Output: {} format: {:?}",
            device.name().unwrap_or_default(),
            format
        );
        assert_eq!(
            format.sample_format(),
            rodio::cpal::SampleFormat::F32,
            "loopback probe supports f32 only"
        );
        let peak = Arc::new(AtomicU32::new(0));
        let measured = peak.clone();
        let stream = device
            .build_input_stream(
                &format.config(),
                move |data: &[f32], _| {
                    let max = data.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                    measured.fetch_max(max.to_bits(), Ordering::Relaxed);
                },
                |e| eprintln!("Loopback: {e}"),
                None,
            )
            .expect("loopback stream");
        stream.play().expect("start loopback");
        let track =
            Track::load(std::path::Path::new(args.get(2).expect("audio path"))).expect("decode");
        let mut player = Player::new().expect("output");
        player.set_volume(1.0);
        player.start(&track, 30.0, false).expect("start");
        std::thread::sleep(std::time::Duration::from_secs(3));
        println!(
            "Loopback combined-output peak: {:.6}; playback position: {:.3}",
            f32::from_bits(peak.load(Ordering::Relaxed)),
            player.position()
        );
        return;
    }
    if args.get(1).map(String::as_str) == Some("--switch-check") {
        let t =
            Track::load(std::path::Path::new(args.get(2).expect("audio path"))).expect("decode");
        let mut p = Player::new().expect("audio output");
        p.start(&t, 30.0, true).expect("start paused");
        let old = p.device_name.clone();
        p.next_output(Some(&t)).expect("switch output");
        println!(
            "Switched {old} -> {}; position {:.3}; paused {}",
            p.device_name,
            p.position(),
            p.sink.is_paused()
        );
        assert!(p.sink.is_paused() && (p.position() - 30.0).abs() < 0.1);
        return;
    }
    if args.get(1).map(String::as_str) == Some("--audio-devices") {
        use rodio::cpal::traits::{DeviceTrait, HostTrait};
        let default = rodio::cpal::default_host()
            .default_output_device()
            .and_then(|d| d.name().ok());
        println!("Default: {:?}", default);
        for (i, device) in Player::outputs().expect("enumerate").iter().enumerate() {
            println!("{}: {}", i, device.name().unwrap_or_default());
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("--live-check") {
        let path = args.get(2).expect("audio file");
        let t = Track::load(std::path::Path::new(path)).expect("decode");
        let mut player = Player::new().expect("audio device");
        player.start(&t, 30.0, false).expect("play");
        let mapping = Mapping::load();
        let mut visual = Visual::default();
        visual.set_track(&t.title, t.duration());
        visual.set_beat(t.bpm, t.confidence, 0.0);
        let mut previous = 30.0;
        let mut frame = 0;
        loop {
            let pos = player.position();
            let mut f = t.at(pos);
            f.transient = false;
            if let Some(event) = t.onset_between(previous, pos) {
                f.transient = true;
                f.timestamp = event;
            }
            previous = pos;
            visual.update(&f, get_frame_time().min(0.1), &mapping);
            visual.draw(0, pos, &mapping, 1.0, 0);
            if pos >= 30.0 + frame as f32 {
                let name = format!("docs/qa/screenshots/live-{}.png", frame);
                get_screen_data().export_png(&name);
                println!(
                    "position={:.3} bass={:.3} high={:.3} transient={}",
                    pos, f.bands[1], f.bands[5], f.transient
                );
                frame += 1;
            }
            if frame == 4 {
                break;
            }
            next_frame().await;
        }
        return;
    }
    if let Some(path) = std::env::args().nth(1) {
        if path == "--probe" {
            let path = std::env::args().nth(2).expect("--probe requires a file");
            let t = Track::load(std::path::Path::new(&path)).expect("decode");
            let mut p = Player::new().expect("audio device");
            p.start(&t, 30.0, false).expect("start");
            std::thread::sleep(std::time::Duration::from_secs(2));
            let before = p.position();
            p.sink.pause();
            std::thread::sleep(std::time::Duration::from_millis(300));
            let paused = p.position();
            println!(
                "played position={before:.3}s paused={paused:.3}s bass={:.3} high={:.3}",
                t.at(before).bands[1],
                t.at(before).bands[5]
            );
            assert!(before > 31.0 && (paused - before).abs() < 0.1);
            p.start(&t, 60.0, false).expect("seek");
            std::thread::sleep(std::time::Duration::from_millis(400));
            println!("seek position={:.3}s", p.position());
            assert!(p.position() >= 60.1 && p.position() < 61.0);
            return;
        }
        if path == "--inspect" {
            let path = std::env::args().nth(2).expect("--inspect requires a file");
            let t = Track::load(std::path::Path::new(&path)).expect("decode");
            println!(
                "duration={:.2}s rate={} channels={} windows={} bpm={:.1} confidence={:.3} scale={:?}",
                t.duration(),
                t.rate,
                t.channels,
                t.features.len(),
                t.bpm,
                t.confidence,
                t.band_scale
            );
            let mut rare = 0.0f32;
            let mut active = 0usize;
            let dt = t.hop as f32 / t.rate as f32;
            for f in &t.features {
                let level = f.rms / t.rms_scale;
                let sustained = ((level - 0.81648) / 0.5).clamp(0.0, 1.0);
                let transient: f32 = if f.transient && level > 0.81648 {
                    0.9
                } else {
                    0.0
                };
                let target = sustained.max(transient);
                let speed = if target > rare { 12.0 } else { 3.0 };
                rare += (target - rare) * (1.0 - (-dt * speed).exp());
                if rare > 0.025 {
                    active += 1;
                }
            }
            println!(
                "Estimated visible background-bar time: {:.1}%",
                100.0 * active as f32 / t.features.len().max(1) as f32
            );
            let strong = t
                .features
                .iter()
                .filter(|f| f.rms / t.rms_scale > 0.81648)
                .count();
            if let Some(maximum) = t.features.iter().max_by(|a, b| a.rms.total_cmp(&b.rms)) {
                println!(
                    "RMS p90={:.4} strong-windows={} ({:.1}%) peak={:.4} at {:.3}s",
                    t.rms_scale,
                    strong,
                    100.0 * strong as f32 / t.features.len().max(1) as f32,
                    maximum.rms,
                    maximum.timestamp
                );
            }
            for sec in [0.0, 10.0, 30.0, 60.0, 90.0] {
                if sec < t.duration() {
                    let f = t.at(sec);
                    println!(
                        "{sec:.1}s rms={:.4} bands={:?} flux={:.4}",
                        f.rms, f.bands, f.spectral_flux
                    );
                }
            }
            return;
        }
    }
    let mut player = match Player::new() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Audio device: {e}");
            return;
        }
    };
    let mut track: Option<Track> = None;
    let mut mode = 0usize;
    let mut diagnostics = false;
    let mut looping = false;
    let mut config = Mapping::load();
    let mut visual = Visual::default();
    let mut intensity = 1.0f32;
    let mut bpm_override = 0.0f32;
    let mut phase_offset = 0.0f32;
    let mut palette = 0;
    let mut previous_position = 0.0f32;
    let mut output_notice = 10.0f32;
    let mut speed_notice = 8.0f32;
    let mut output_message = format!("Output: {}", player.device_name);
    let mut status = String::from("Press O to open an audio file");
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--capture") {
        let scene: usize = args.get(2).expect("scene").parse().expect("scene number");
        let seconds: f32 = args.get(3).expect("seconds").parse().expect("timestamp");
        let output = args.get(4).expect("output png");
        let feature = if let Some(path) = args.get(5) {
            Track::load(std::path::Path::new(path))
                .expect("decode")
                .at(seconds)
        } else {
            Default::default()
        };
        let mut visual = Visual::default();
        let mapping = Mapping::load();
        for _ in 0..90 {
            visual.update(&feature, 1.0 / 60.0, &mapping);
        }
        for _ in 0..3 {
            visual.draw(scene, seconds, &mapping, 1.0, 0);
            next_frame().await;
        }
        visual.draw(scene, seconds, &mapping, 1.0, 0);
        get_screen_data().export_png(output);
        return;
    }
    if let Some(path) = std::env::args().nth(1) {
        if path != "--inspect" {
            match Track::load(std::path::Path::new(&path)) {
                Ok(t) => match player.start(&t, 0.0, false) {
                    Ok(()) => {
                        visual.set_track(&t.title, t.duration());
                        visual.set_beat(t.bpm, t.confidence, 0.0);
                        status = path;
                        track = Some(t);
                    }
                    Err(e) => status = e,
                },
                Err(e) => status = e,
            }
        }
    }
    loop {
        let dt = get_frame_time().min(0.1);
        speed_notice = (speed_notice - dt).max(0.0);
        let direction = (is_key_down(KeyCode::W) as i32 - is_key_down(KeyCode::S) as i32) as f32;
        if direction != 0.0 {
            config.speed = (config.speed + direction * dt * 0.8).clamp(0.0, 4.0);
            speed_notice = 3.0;
        }
        output_notice = (output_notice - dt).max(0.0);
        if is_key_pressed(KeyCode::N) {
            match player.next_output(track.as_ref()) {
                Ok(()) => output_message = format!("Output: {}", player.device_name),
                Err(e) => output_message = format!("Output error: {e}"),
            };
            output_notice = 8.0;
            previous_position = player.position();
        }
        if is_key_pressed(KeyCode::O) {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Audio", &["mp3", "wav", "flac", "ogg"])
                .pick_file()
            {
                clear_background(BLACK);
                draw_text("Loading and analyzing audio...", 30.0, 50.0, 28.0, WHITE);
                next_frame().await;
                match Track::load(&path) {
                    Ok(t) => match player.start(&t, 0., false) {
                        Ok(()) => {
                            visual.set_track(&t.title, t.duration());
                            visual.set_beat(t.bpm, t.confidence, 0.0);
                            status = format!("{}", path.display());
                            previous_position = 0.0;
                            track = Some(t)
                        }
                        Err(e) => status = e,
                    },
                    Err(e) => status = e,
                }
            }
        }
        if is_key_pressed(KeyCode::Key1) {
            mode = 0
        }
        if is_key_pressed(KeyCode::Key2) {
            mode = 1
        }
        if is_key_pressed(KeyCode::Key3) {
            mode = 2
        }
        if is_key_pressed(KeyCode::D) {
            diagnostics = !diagnostics
        }
        if is_key_pressed(KeyCode::L) {
            looping = !looping
        }
        if is_key_pressed(KeyCode::C) {
            palette += 1
        }
        if is_key_pressed(KeyCode::M) {
            config.motion = if config.motion > 0.1 { 0.0 } else { 1.0 };
            config.flash = if config.motion == 0.0 { 0.0 } else { 0.5 };
        }
        if is_key_pressed(KeyCode::F5) {
            config = Mapping::load()
        }
        if is_key_pressed(KeyCode::Up) {
            intensity = (intensity + 0.1).min(2.)
        }
        if is_key_pressed(KeyCode::Down) {
            intensity = (intensity - 0.1).max(0.)
        }
        if is_key_pressed(KeyCode::Equal) {
            player.set_volume(player.volume + 0.05)
        }
        if is_key_pressed(KeyCode::Minus) {
            player.set_volume(player.volume - 0.05)
        }
        if is_key_pressed(KeyCode::LeftBracket) {
            bpm_override = (if bpm_override == 0.0 {
                170.0
            } else {
                bpm_override - 1.0
            })
            .max(40.)
        }
        if is_key_pressed(KeyCode::RightBracket) {
            bpm_override = (if bpm_override == 0.0 {
                170.0
            } else {
                bpm_override + 1.0
            })
            .min(240.)
        }
        if is_key_pressed(KeyCode::Backspace) {
            bpm_override = 0.0
        }
        if is_key_pressed(KeyCode::P) {
            phase_offset += 0.05
        }
        if let Some(t) = &track {
            if is_key_pressed(KeyCode::Space) {
                if player.sink.is_paused() {
                    player.sink.play()
                } else {
                    player.sink.pause()
                }
            }
            let pos = player.position();
            let seek = if is_key_pressed(KeyCode::R) {
                Some(0.)
            } else if is_key_pressed(KeyCode::Left) {
                Some((pos - 5.).max(0.))
            } else if is_key_pressed(KeyCode::Right) {
                Some((pos + 5.).min(t.duration()))
            } else if looping && player.sink.empty() {
                Some(0.)
            } else {
                None
            };
            if let Some(s) = seek {
                if let Err(e) = player.start(t, s, player.sink.is_paused()) {
                    status = e
                }
            }
            let pos = player.position().min(t.duration());
            let mut f = t.at(pos);
            f.transient = false;
            if let Some(event_time) = t.onset_between(previous_position, pos) {
                f.transient = true;
                f.timestamp = event_time;
            }
            let beat_bpm = if bpm_override > 0.0 {
                bpm_override
            } else {
                t.bpm
            };
            let beat_confidence = if bpm_override > 0.0 {
                1.0
            } else {
                t.confidence
            };
            visual.set_beat(beat_bpm, beat_confidence, phase_offset);
            previous_position = pos;
            visual.update(&f, dt, &config);
            visual.draw(mode, pos, &config, intensity, palette);
            if output_notice > 0.0 {
                draw_rectangle(
                    8.0,
                    screen_height() - 60.0,
                    screen_width() - 16.0,
                    50.0,
                    Color::new(0.0, 0.0, 0.0, 0.8),
                );
                draw_text(
                    &format!(
                        "{} | N: change output | volume {:.0}%",
                        output_message,
                        player.volume * 100.0
                    ),
                    16.0,
                    screen_height() - 28.0,
                    20.0,
                    WHITE,
                );
            }
            if diagnostics {
                let bpm = if bpm_override > 0.0 {
                    bpm_override
                } else {
                    t.bpm
                };
                let phase = (pos * bpm / 60.0 + phase_offset).fract();
                draw_rectangle(8., 8., 690., 155., Color::new(0., 0., 0., 0.75));
                let rows=[format!("{}  {:0.1}/{:0.1}s  volume {:0.0}%  loop {}",status,pos,t.duration(),player.volume*100.,looping),format!("BPM {:0.0} confidence {:0.2} phase {:0.2} | RMS {:0.3} flux {:0.3}",bpm,t.confidence,phase,f.rms,f.spectral_flux),format!("bands {:?} | onset {} | {:0.1} FPS",f.bands.map(|v|(v*1000.).round()/1000.),f.transient,get_fps()),"O open | Space pause | arrows seek/intensity | R restart | W/S speed | N output".into(),"D overlay | +/- volume | C palette | M reduce motion/flash | F5 reload mapping".into(),"[ / ] BPM override | Backspace auto | P phase offset".into()];
                for (i, row) in rows.iter().enumerate() {
                    draw_text(row, 16., 30. + i as f32 * 23., 20., WHITE);
                }
            }
        } else {
            visual.draw(mode, get_time() as f32, &config, 0.0, palette);
            draw_text(&status, 30., 50., 28., WHITE);
            draw_text(
                &format!("{} | N changes output", output_message),
                30.,
                110.,
                20.,
                WHITE,
            );
            draw_text(
                "O open audio   |   1/2/3 scenes   |   W/S speed   |   D diagnostics",
                30.,
                80.,
                20.,
                WHITE,
            );
        }
        if speed_notice > 0.0 {
            draw_rectangle(
                screen_width() - 260.0,
                12.0,
                248.0,
                42.0,
                Color::new(0.0, 0.0, 0.0, 0.8),
            );
            draw_text(
                &format!("SPEED {:.2}x   W / S", config.speed),
                screen_width() - 248.0,
                39.0,
                22.0,
                WHITE,
            );
        }
        next_frame().await;
    }
}
