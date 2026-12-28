//! By hand, with a real video or a folder of a Steam clip:
//! OGB_CLIP=<path> cargo test --test real_clips -- --ignored --nocapture
use opengamebar::gallery::{Item, Kind, playable};
use opengamebar::platform;
use std::time::{Duration, Instant, SystemTime};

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
    let picture = platform::video_frame(&source, length / 2, 640).unwrap();
    let picture = image::load_from_memory(&picture).unwrap();
    println!("picture {} x {}", picture.width(), picture.height());
    step("picture");
    let target = std::env::temp_dir().join(format!("ogb-part-{}.mp4", std::process::id()));
    let (start, end) = (length / 4, length / 4 + Duration::from_millis(1500));
    platform::cut_video(&source, start, end, &target, None).unwrap();
    step("cut");
    let part = platform::video_length(&target).unwrap();
    std::fs::remove_file(&target).unwrap();
    println!("part {part:?}");
    let look = platform::video_look(&source).unwrap();
    for megabytes in [5, 20] {
        let Ok(shape) = opengamebar::share::shape(look, length, megabytes) else { continue };
        platform::cut_video(&source, Duration::ZERO, length, &target, Some(&shape)).unwrap();
        step(&format!("at most {megabytes} MB"));
        let (size, got) = (std::fs::metadata(&target).unwrap().len(), platform::video_look(&target).unwrap());
        std::fs::remove_file(&target).unwrap();
        println!("{look:?} -> {shape:?}: {size} bytes, {got:?}");
        assert!(size as f64 <= opengamebar::share::bytes(megabytes) as f64 * 1.1);
    }
    assert!(part.as_secs_f64() > 1.35 && part.as_secs_f64() < 1.7);
}
