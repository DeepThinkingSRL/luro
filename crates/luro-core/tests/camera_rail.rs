use luro_core::CinematicTrack;
fn rail() -> CinematicTrack {
    let mut t = CinematicTrack::preset_boss_reveal();
    let mut key = t.keyframes[0].clone();
    t.keyframes = [(0., 0.), (1., 1.), (3., 2.)]
        .into_iter()
        .map(|(time, x)| {
            key.time = time;
            key.camera_pos = [x, 1., 4.];
            key.camera_target = [x, 0., 0.];
            key.fov_degrees = 45. + x;
            key.clone()
        })
        .collect();
    t
}
fn x(t: &CinematicTrack, s: f32) -> f32 {
    t.sample(s).unwrap().camera_pos[0]
}
fn enabled(t: &CinematicTrack) -> CinematicTrack {
    let text = ron::to_string(t).unwrap();
    assert!(!text.contains("camera_rail"));
    ron::from_str(&text.replacen("(", "(camera_rail:true,", 1)).unwrap()
}
#[test]
fn legacy_unchanged() {
    let t = rail();
    assert_eq!(x(&t, 0.25), 0.15625);
    assert_eq!(x(&t, 2.), 1.5);
    assert_eq!(
        ron::from_str::<CinematicTrack>(&ron::to_string(&t).unwrap()).unwrap(),
        t
    );
}
#[test]
fn continuous_at_uneven_waypoint() {
    let t = enabled(&rail());
    let l = (1. - x(&t, 0.999)) * 1000.;
    let r = (x(&t, 1.001) - 1.) * 1000.;
    println!("speed: {l} {r}");
    assert!(l > 0.5 && (l - r).abs() < 0.01);
    assert_eq!(x(&t, 1.), 1.);
    assert!(ron::to_string(&t).unwrap().contains("camera_rail:true"));
}
#[test]
fn hard_cut_isolates_shots() {
    let mut t = rail();
    t.cuts = vec![3.];
    let a = enabled(&t);
    assert_eq!(x(&a, 0.5), 0.5);
    assert_eq!(x(&a, 2.99), 1.);
    assert_eq!(x(&a, 3.), 2.);
    t.cuts = vec![1.];
    let b = enabled(&t);
    assert_eq!(x(&b, 0.99), 0.);
    assert_eq!(x(&b, 1.), 1.);
    assert_eq!(x(&b, 2.), 1.5);
}
#[test]
fn no_overshoot() {
    let mut t = enabled(&rail());
    t.keyframes[1].time = 0.1;
    t.keyframes[1].fov_degrees = 60.;
    for i in 0..=300 {
        let s = t.sample(i as f32 / 100.).unwrap();
        assert!((45.0..=60.0).contains(&s.fov_degrees));
        assert_eq!(s.camera_pos[0], s.camera_target[0]);
        assert!((0.0..=2.0).contains(&s.camera_pos[0]));
    }
}
