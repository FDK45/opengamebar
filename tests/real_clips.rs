//! By hand, with a real video or a folder of a Steam clip:
//! OGB_CLIP=<path> cargo test --test real_clips -- --ignored --nocapture
use opengamebar::gallery::{Item, Kind, playable};
use opengamebar::platform;
use std::time::{Duration, Instant, SystemTime};

/// Without sound, so it disturbs nobody.
#[test]
#[ignore = "needs a real video"]
fn plays_a_real_video() {
    platform::init_thread();
    let path = std::path::PathBuf::from(std::env::var_os("OGB_CLIP").expect("OGB_CLIP"));
    let begin = Instant::now();
    let mut player = platform::Player::open(&path, || {}).unwrap();
    player.volume(0.0);
    let wait = |player: &mut platform::Player, what: &str| {
        let start = Instant::now();
        loop {
            if let Some(picture) = player.picture() {
                println!("{what}: {} x {} after {:?}", picture.width(), picture.height(), start.elapsed());
                return picture;
            }
            assert!(!player.failed() && start.elapsed() < Duration::from_secs(5), "{what}: failed {}", player.failed());
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let first = wait(&mut player, "first picture");
    println!("open {:?}, length {:?}", begin.elapsed(), player.length());
    assert!(!player.playing());
    let middle = player.length() / 2;
    player.seek(middle);
    let other = wait(&mut player, "in the middle");
    assert_ne!(first.pixels(), other.pixels());
    // as when dragging: many places in a row, the last one counts
    for i in 0..50 {
        player.seek(middle + Duration::from_millis(10 * i));
        player.picture();
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(600));
    while player.picture().is_some() {
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("dragged to {:?}, wanted {:?}", player.position(), middle + Duration::from_millis(490));
    assert!(player.position().abs_diff(middle + Duration::from_millis(490)) < Duration::from_millis(60));
    player.seek(Duration::ZERO);
    wait(&mut player, "back at the start");
    player.play();
    let (start, mut count) = (Instant::now(), 0);
    while start.elapsed() < Duration::from_secs(2) {
        count += u32::from(player.picture().is_some());
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("{count} pictures in 2 s, now at {:?}", player.position());
    assert!(count > 20 && player.playing());
    player.pause();
}

#[test]
#[ignore = "needs a real video"]
fn length_picture_and_part_of_a_real_video() {
    platform::init_thread();
    let path = std::path::PathBuf::from(std::env::var_os("OGB_CLIP").expect("OGB_CLIP"));
    let kind = if path.is_dir() { Kind::SteamClip } else { Kind::Video };
    let time = Instant::now();
    let step = |name: &str| println!("{name}: {:?}", time.elapsed());
    let source = playable(&Item { path, kind, game: String::new(), source: "", time: SystemTime::now(), size: 0, preview: None }).unwrap();
    step("joined");
    println!("small picture: {:?}", platform::thumbnail(&source, 384, 216).map(|(w, h, _)| (w, h)));
    let length = platform::video_length(&source).unwrap();
    println!("length {length:?}");
    let mut found = Vec::new();
    platform::video_frames(&source, &[length / 4, length / 2, length], 640, &mut |i, data| {
        found.push(data);
        i < 1
    })
    .unwrap();
    assert_eq!(found.len(), 2);
    let picture = found.remove(1);
    let picture = image::load_from_memory(&picture).unwrap();
    println!("picture {} x {}", picture.width(), picture.height());
    step("picture");
    let target = std::env::temp_dir().join(format!("ogb-part-{}.mp4", std::process::id()));
    let (start, end) = (length / 4, length / 4 + Duration::from_millis(1500));
    platform::cut_video(&source, start, end, &target, None, false).unwrap();
    step("cut");
    let part = platform::video_length(&target).unwrap();
    std::fs::remove_file(&target).unwrap();
    println!("part {part:?}");
    let look = platform::video_look(&source).unwrap();
    println!("H.265: {}", platform::can_hevc());
    for (megabytes, hevc) in [(5, false), (20, false), (5, true), (0, true)].into_iter().filter(|(_, hevc)| !hevc || platform::can_hevc()) {
        if megabytes == 0 {
            platform::cut_video(&source, start, end, &target, None, true).unwrap();
            println!("part as H.265: {} bytes, {:?}", std::fs::metadata(&target).unwrap().len(), platform::video_look(&target).unwrap());
            std::fs::remove_file(&target).unwrap();
            continue;
        }
        let Ok(shape) = opengamebar::share::shape(look, length, megabytes, hevc) else { continue };
        platform::cut_video(&source, Duration::ZERO, length, &target, Some(&shape), hevc).unwrap();
        step(&format!("at most {megabytes} MB, H.265 {hevc}"));
        let (size, got) = (std::fs::metadata(&target).unwrap().len(), platform::video_look(&target).unwrap());
        std::fs::remove_file(&target).unwrap();
        println!("{look:?} -> {shape:?}: {size} bytes, {got:?}");
        assert!(size as f64 <= opengamebar::share::bytes(megabytes) as f64 * 1.1);
    }
    assert!(part.as_secs_f64() > 1.35 && part.as_secs_f64() < 1.7);
}
