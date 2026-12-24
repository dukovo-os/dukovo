// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dukui_render::image::{Alpha, ImageKind};
use settings_file::desktop::ScreenWallpaper;

use super::*;

/// The pictures the repository ships.
fn shipped() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../wallpapers")
}

fn screen(key: &str, x: i32, width: u32, height: u32, scale: f64) -> Screen {
    Screen { key: key.into(), x, y: 0, width, height, scale }
}

fn settings(picture: &str, fit: Fit) -> Wallpaper {
    Wallpaper {
        picture: Picture::Named(picture.into()),
        fit,
        ..settings_file::desktop::Desktop::default().wallpaper
    }
}

fn whole_screen(width: u32, height: u32) -> Canvas {
    Canvas { left: 0, top: 0, width, height }
}

#[test]
fn a_color_fills_the_screen_whatever_the_theme() {
    let folder = crate::scratch::folder("wallpaper-color");
    let mut painter = Painter::new(folder, None);
    let set = Wallpaper { picture: Picture::Color(0x1b_3a_5c), ..settings("", Fit::Fill) };
    let shown = &assign(&set, &[screen("a", 0, 3, 2, 1.0)])[0];
    for scheme in [Scheme::Dark, Scheme::Light] {
        let drawn = painter.paint(shown, scheme);
        assert_eq!((drawn.pixels, drawn.said.len()), ([0x5c, 0x3a, 0x1b, 0xff].repeat(6), 0));
    }
}

#[test]
fn a_screen_of_its_own_picture_has_it_unless_one_spans_them() {
    let mut set = settings("twilight", Fit::Fill);
    set.screens.insert(
        "b".into(),
        ScreenWallpaper {
            picture: Some(Picture::Named("tide".into())),
            fit: Some(Fit::Tile),
            ..ScreenWallpaper::default()
        },
    );
    let screens = [screen("a", 0, 1920, 1080, 1.0), screen("b", 1920, 2560, 1440, 2.0)];
    let shown = assign(&set, &screens);
    assert_eq!((shown[0].fit, shown[0].canvas), (Fit::Fill, whole_screen(1920, 1080)));
    assert_eq!((shown[1].fit, &shown[1].picture), (Fit::Tile, &Picture::Named("tide".into())));
    set.span = true;
    let shown = assign(&set, &screens);
    assert_eq!(shown[1].picture, shown[0].picture);
    // 3200 by 1080 points around both, in each screen's own pixels.
    assert_eq!(shown[0].canvas, Canvas { left: 0, top: 0, width: 3200, height: 1080 });
    assert_eq!(shown[1].canvas, Canvas { left: -3840, top: 0, width: 6400, height: 2160 });
}

#[test]
fn each_fit_places_the_picture_as_its_name_says() {
    let canvas = whole_screen(1000, 500);
    let placed = |fit, size| {
        let c = cut(fit, canvas, size);
        (c.left, c.top, c.width, c.height, c.tile)
    };
    assert_eq!(placed(Fit::Fill, (400, 400)), (0, -250, 1000, 1000, false));
    assert_eq!(placed(Fit::Fit, (400, 400)), (250, 0, 500, 500, false));
    assert_eq!(placed(Fit::Stretch, (400, 400)), (0, 0, 1000, 500, false));
    assert_eq!(placed(Fit::Center, (400, 600)), (300, -50, 400, 600, false));
    assert_eq!(placed(Fit::Tile, (400, 600)), (0, 0, 400, 600, true));
}

fn picture(width: u16, height: u16, pixels: &[[u8; 4]]) -> Image {
    Image::new(width, height, pixels.concat(), Alpha::Straight).unwrap()
}

/// The red of each pixel.
fn reds(pixels: &[u8]) -> Vec<u8> {
    pixels.as_chunks::<4>().0.iter().map(|p| p[2]).collect()
}

const GRAY: [[u8; 4]; 2] = [[0, 0, 0, 255], [200, 200, 200, 255]];

#[test]
fn shrinking_averages_the_area_and_growing_blends_the_neighbors() {
    let four = [GRAY[0], GRAY[1], GRAY[1], GRAY[1]];
    let of = |image: &Image, width, cut| reds(&draw(image, cut, width, 1, [9, 9, 9]));
    let cut = |left, width, tile| Cut { left, top: 0, width, height: 1, tile };
    assert_eq!(of(&picture(4, 1, &four), 2, cut(0, 2, false)), [100, 200]);
    assert_eq!(of(&picture(2, 1, &GRAY), 4, cut(0, 4, false)), [0, 50, 150, 200]);
    assert_eq!(of(&picture(2, 1, &GRAY), 4, cut(1, 2, false)), [9, 0, 200, 9]);
    assert_eq!(of(&picture(2, 1, &GRAY), 5, cut(1, 2, true)), [200, 0, 200, 0, 200]);
}

#[test]
fn the_pixels_are_blue_first_over_the_ground_where_the_picture_is_clear() {
    let image = picture(2, 1, &[[255, 0, 0, 255], [0, 0, 0, 0]]);
    let cut = Cut { left: 0, top: 0, width: 2, height: 1, tile: false };
    assert_eq!(draw(&image, cut, 2, 1, [1, 2, 3]), [0, 0, 255, 255, 3, 2, 1, 255]);
}

/// A folder with `name.svg` of one color for each of `pictures`.
fn pictures(pictures: &[(&str, &str)]) -> PathBuf {
    let folder = crate::scratch::folder("pictures");
    for (name, color) in pictures {
        let svg = format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 9'>\
             <rect width='16' height='9' fill='{color}'/></svg>"
        );
        fs::write(folder.join(format!("{name}.svg")), svg).unwrap();
    }
    folder
}

fn first_red(painter: &mut Painter, set: &Wallpaper, scheme: Scheme) -> (u8, usize) {
    let shown = assign(set, &[screen("a", 0, 32, 18, 1.0)]);
    let drawn = painter.paint(&shown[0], scheme);
    assert_eq!(drawn.pixels.len(), 32 * 18 * 4);
    (drawn.pixels[2], drawn.said.len())
}

#[test]
fn the_light_theme_has_a_pictures_light_side_where_there_is_one() {
    let folder = pictures(&[
        ("twilight", "#100000"),
        ("daybreak", "#200000"),
        ("tide", "#300000"),
        ("tide.light", "#400000"),
        ("ember", "#500000"),
    ]);
    let mut painter = Painter::new(folder.clone(), None);
    let [dark, light] = [Scheme::Dark, Scheme::Light];
    let mut of = |name: &str, scheme| first_red(&mut painter, &settings(name, Fit::Fill), scheme).0;
    assert_eq!((of("twilight", dark), of("twilight", light)), (0x10, 0x20));
    assert_eq!((of("tide", dark), of("tide", light)), (0x30, 0x40));
    assert_eq!(of("ember", light), 0x50);
    let mut unmatched = settings("tide", Fit::Fill);
    unmatched.match_theme = false;
    assert_eq!(first_red(&mut painter, &unmatched, light).0, 0x30);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn high_contrast_has_no_picture() {
    let folder = pictures(&[("twilight", "#100000")]);
    let shown = assign(&settings("twilight", Fit::Fill), &[screen("a", 0, 32, 18, 1.0)]);
    let drawn = Painter::new(folder.clone(), None).paint(&shown[0], Scheme::HighContrast);
    assert_eq!(drawn.pixels, [0, 0, 0, 0xff].repeat(32 * 18));
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_picture_that_does_not_read_gives_twilight_then_a_plain_color_and_says_why_once() {
    let folder = pictures(&[("twilight", "#100000")]);
    fs::write(folder.join("broken.svg"), "<svg").unwrap();
    let mut painter = Painter::new(folder.clone(), None);
    let broken = settings("broken", Fit::Fill);
    assert_eq!(first_red(&mut painter, &broken, Scheme::Dark), (0x10, 1));
    assert_eq!(first_red(&mut painter, &broken, Scheme::Dark), (0x10, 0));
    let mut own = settings("x", Fit::Fill);
    own.picture = Picture::File(folder.join("none.png"));
    assert_eq!(first_red(&mut painter, &own, Scheme::Dark), (0x10, 1));
    fs::remove_file(folder.join("twilight.svg")).unwrap();
    assert_eq!(first_red(&mut painter, &broken, Scheme::Dark), (DARK_GROUND[0], 1));
    assert_eq!(
        first_red(&mut painter, &settings("../x", Fit::Fill), Scheme::Dark).0,
        DARK_GROUND[0]
    );
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_raster_picture_is_read_and_tiled_at_its_own_size() {
    let folder = crate::scratch::folder("raster");
    let file = folder.join("two.png");
    fs::write(&file, picture(2, 1, &GRAY).encode(ImageKind::Png).unwrap()).unwrap();
    let mut set = settings("x", Fit::Tile);
    set.picture = Picture::File(file);
    let shown = assign(&set, &[screen("a", 0, 5, 1, 2.0)]);
    let drawn = Painter::new(folder.clone(), None).paint(&shown[0], Scheme::Dark);
    assert_eq!(reds(&drawn.pixels), [0, 200, 0, 200, 0]);
    fs::remove_dir_all(folder).unwrap();
}

fn copies(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .map_or_else(|_| Vec::new(), |entries| entries.map(|e| e.unwrap().path()).collect())
}

#[test]
fn a_slow_screen_is_kept_and_a_copy_of_another_length_is_made_again() {
    let folder = pictures(&[("twilight", "#100000")]);
    let cache = folder.join("cache");
    let mut painter = Painter::new(folder.clone(), Some(cache.clone()));
    let shown = assign(&settings("twilight", Fit::Fill), &[screen("a", 0, 32, 18, 1.0)]);
    painter.slow = Duration::from_hours(1);
    painter.paint(&shown[0], Scheme::Dark);
    assert!(copies(&cache).is_empty());
    painter.slow = Duration::ZERO;
    let made = painter.paint(&shown[0], Scheme::Dark).pixels;
    let copy = copies(&cache)[0].clone();
    assert_eq!(fs::read(&copy).unwrap(), made);
    // The copy is what is shown, while it has its length.
    fs::write(&copy, vec![7; made.len()]).unwrap();
    assert_eq!(painter.paint(&shown[0], Scheme::Dark).pixels, vec![7; made.len()]);
    fs::write(&copy, [7; 3]).unwrap();
    assert_eq!(painter.paint(&shown[0], Scheme::Dark).pixels, made);
    assert_eq!(fs::read(&copy).unwrap(), made);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn no_copy_is_kept_of_a_slide_show_s_pictures() {
    let folder = pictures(&[("twilight", "#100000"), ("tide", "#001000")]);
    let cache = folder.join("cache");
    let mut painter = Painter::new(folder.clone(), Some(cache.clone()));
    painter.slow = Duration::ZERO;
    for name in ["twilight", "tide", "twilight"] {
        let mut shown = assign(&settings(name, Fit::Fill), &[screen("a", 0, 32, 18, 1.0)]);
        shown[0].passing = true;
        painter.paint(&shown[0], Scheme::Dark);
    }
    assert!(copies(&cache).is_empty());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn at_most_twelve_copies_are_kept_and_the_least_used_goes() {
    let folder = pictures(&[("twilight", "#100000")]);
    let cache = folder.join("cache");
    let mut painter = Painter::new(folder.clone(), Some(cache.clone()));
    painter.slow = Duration::ZERO;
    let mut paint = |width| {
        let set = settings("twilight", Fit::Fill);
        painter.paint(&assign(&set, &[screen("a", 0, width, 2, 1.0)])[0], Scheme::Dark);
    };
    let age = |path: &Path, seconds| {
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
    };
    for width in 1..=12 {
        paint(width);
        let new = copies(&cache)
            .into_iter()
            .find(|p| fs::metadata(p).unwrap().len() == u64::from(width) * 8);
        age(&new.unwrap(), u64::from(width));
    }
    // Used again, the oldest is the newest.
    paint(1);
    paint(13);
    let mut lengths: Vec<u64> =
        copies(&cache).iter().map(|p| fs::metadata(p).unwrap().len() / 8).collect();
    lengths.sort_unstable();
    assert_eq!(lengths, [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13]);
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn every_shipped_picture_draws_whole() {
    const NAMES: [&str; 6] = ["aurora", "daybreak", "ember", "ridgeline", "tide", "twilight"];
    for name in NAMES {
        let bytes = fs::read(shipped().join(format!("{name}.svg"))).unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(!text.contains("<metadata") && !text.contains("c2pa"), "{name}");
        // In two parts, as a tool that looks for license lines reads this one.
        let license = concat!("SPDX-License-", "Identifier: Apache-2.0 OR MIT");
        assert!(text.contains(license), "{name}");
        draws_whole(name, &bytes, (640, 360));
    }
}

#[test]
fn the_picture_of_the_sdks_test_machine_draws_whole() {
    // `ob sdk` fills its two places in (tools/xtask/src/sdk/machine/picture.rs).
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../image/sdk/test-machine.svg");
    let drawing = fs::read_to_string(file).unwrap();
    let filled = drawing.replace("@WRENCH@", "600").replace("@WORDS@", "M624 19 L632 9 L632 19 Z");
    draws_whole("test-machine", filled.as_bytes(), (1600, 1000));
}

/// Fails unless the picture `name`, in `bytes`, is drawn at `size` with no
/// pixel left clear.
fn draws_whole(name: &str, bytes: &[u8], (width, height): (u16, u16)) {
    let image = Image::decode_within(bytes, width, height).unwrap();
    assert_eq!((image.width(), image.height()), (width, height), "{name}");
    let clear = image.drawn_pixels().as_chunks::<4>().0.iter().any(|p| p[3] != 255);
    assert!(!clear, "{name} leaves pixels clear");
}

#[test]
fn the_picture_that_costs_the_most_to_draw_is_within_the_limits_at_4k() {
    // What it costs is Aurora's blur.
    draws_whole("aurora", &fs::read(shipped().join("aurora.svg")).unwrap(), (3840, 2160));
}

#[test]
fn auroras_blur_is_drawn() {
    let blurred = fs::read_to_string(shipped().join("aurora.svg")).unwrap();
    assert!(blurred.contains("feGaussianBlur"));
    let sharp = blurred.replace(" filter='url(#bl)'", "");
    let drawn =
        |svg: &str| Image::decode_within(svg.as_bytes(), 320, 180).unwrap().drawn_pixels().to_vec();
    assert_ne!(drawn(&blurred), drawn(&sharp));
}
