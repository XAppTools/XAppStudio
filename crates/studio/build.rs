//! Draw the application mark, toolbar icons and IPA illustration at 3× resolution.
use std::{fs, path::PathBuf};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point,
    SpreadMode, Stroke, Transform,
};

fn color(rgb: u32) -> Color {
    Color::from_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}

fn outline(p: &mut Pixmap, path: &Path, rgb: u32, width: f32) {
    let mut ink = Paint::default();
    ink.set_color(color(rgb));
    p.stroke_path(
        path,
        &ink,
        &Stroke {
            width,
            ..Default::default()
        },
        Transform::from_scale(3., 3.),
        None,
    );
}

fn shape(p: &mut Pixmap, points: &[(f32, f32)], rgb: u32, width: f32) {
    let mut path = PathBuilder::new();
    path.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        path.line_to(x, y);
    }
    if width > 0. {
        outline(p, &path.finish().unwrap(), rgb, width);
    } else {
        path.close();
        let mut ink = Paint::default();
        ink.set_color(color(rgb));
        p.fill_path(
            &path.finish().unwrap(),
            &ink,
            FillRule::Winding,
            Transform::from_scale(3., 3.),
            None,
        );
    }
}

fn package() -> Pixmap {
    let mut p = Pixmap::new(696, 450).unwrap();
    // Traces extend beyond the stack on both sides.
    for (x, dx) in [(12., 1.), (220., -1.)] {
        for (y, dy) in [(44., 16.), (106., -16.)] {
            let trace = [
                (x, y),
                (x + 16. * dx, y),
                (x + 32. * dx, y + dy),
                (x + 54. * dx, y + dy),
            ];
            shape(&mut p, &trace, 0x285173, 1.);
            shape(&mut p, &[(x - 2., y), (x + 2., y)], 0x52badc, 4.);
        }
        for (u, v) in [
            (x + 10. * dx, 75.),
            (x + 47. * dx, 18.),
            (x + 47. * dx, 132.),
        ] {
            shape(&mut p, &[(u - 3., v), (u + 3., v)], 0x3886aa, 1.4);
            shape(&mut p, &[(u, v - 3.), (u, v + 3.)], 0x3886aa, 1.4);
        }
    }

    // Each layer has a darker front edge and a rounded, illuminated top.
    for (y, depth, light, dark, side, rim) in [
        (89., 16., 0x336ae8, 0x1c266c, 0x151f54, 0x467cfa),
        (65., 10., 0x19caf3, 0x2545aa, 0x193785, 0x4abffc),
        (41., 9., 0x4cebf9, 0x2362de, 0x125db4, 0x99f9ff),
    ] {
        let mut face = PathBuilder::new();
        face.move_to(50., y);
        face.line_to(50., y + depth);
        face.quad_to(50., y + depth + 2., 56., y + depth + 5.);
        face.line_to(108., y + depth + 31.);
        face.quad_to(116., y + depth + 35., 124., y + depth + 31.);
        face.line_to(176., y + depth + 5.);
        face.quad_to(182., y + depth + 2., 182., y + depth);
        face.line_to(182., y);
        face.close();
        let mut lid = PathBuilder::new();
        lid.move_to(56., y - 5.);
        lid.line_to(108., y - 31.);
        lid.quad_to(116., y - 35., 124., y - 31.);
        lid.line_to(176., y - 5.);
        lid.quad_to(188., y, 176., y + 5.);
        lid.line_to(124., y + 31.);
        lid.quad_to(116., y + 35., 108., y + 31.);
        lid.line_to(56., y + 5.);
        lid.quad_to(44., y, 56., y - 5.);
        lid.close();
        for (path, start, end, a, b) in [
            (face, (50., y), (175., y), dark, side),
            (lid, (86., y - 26.), (144., y + 32.), light, dark),
        ] {
            let ink = Paint {
                shader: LinearGradient::new(
                    Point::from_xy(start.0, start.1),
                    Point::from_xy(end.0, end.1),
                    vec![
                        GradientStop::new(0., color(a)),
                        GradientStop::new(1., color(b)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                )
                .unwrap(),
                ..Default::default()
            };
            let path = path.finish().unwrap();
            p.fill_path(
                &path,
                &ink,
                FillRule::Winding,
                Transform::from_scale(3., 3.),
                None,
            );
            outline(&mut p, &path, rim, 1.5);
        }
    }
    shape(
        &mut p,
        &[(93., 41.), (109., 51.), (141., 31.)],
        0xffffff,
        8.,
    );
    for (x, y) in [(65., 106.), (73., 110.), (81., 114.)] {
        shape(&mut p, &[(x, y), (x + 3., y + 1.5)], 0x77edff, 2.8);
    }
    p
}

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut logo = Pixmap::new(192, 192).unwrap();
    shape(
        &mut logo,
        &[
            (10., 0.),
            (54., 0.),
            (64., 10.),
            (64., 54.),
            (54., 64.),
            (10., 64.),
            (0., 54.),
            (0., 10.),
        ],
        0x14354a,
        0.,
    );
    shape(
        &mut logo,
        &[(9., 13.), (23., 13.), (55., 51.), (41., 51.)],
        0x54e2fc,
        0.,
    );
    shape(
        &mut logo,
        &[(9., 51.), (23., 51.), (30., 42.), (23., 34.)],
        0x50acff,
        0.,
    );
    shape(
        &mut logo,
        &[(34., 22.), (41., 13.), (55., 13.), (41., 30.)],
        0xdefaff,
        0.,
    );
    let png = logo.encode_png().unwrap();
    fs::write(dir.join("mark.png"), &png)?;
    // ICO with one PNG-compressed 32-bit image.
    let mut ico = vec![0, 0, 1, 0, 1, 0, 192, 192, 0, 0, 1, 0, 32, 0];
    ico.extend((png.len() as u32).to_le_bytes());
    ico.extend(22u32.to_le_bytes());
    ico.extend(png);
    let icon = dir.join("xapp.ico");
    fs::write(&icon, ico)?;
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon(icon.to_str().unwrap())
            .set("ProductName", "XAppStudio")
            .set("FileDescription", "XAppStudio")
            .compile()?;
    }
    let mut console = Pixmap::new(72, 72).unwrap();
    shape(
        &mut console,
        &[(2., 4.), (22., 4.), (22., 20.), (2., 20.), (2., 3.)],
        0x59ddf6,
        2.,
    );
    shape(
        &mut console,
        &[(6., 8.), (10., 12.), (6., 16.)],
        0xe9f1fb,
        2.,
    );
    shape(&mut console, &[(12., 16.), (18., 16.)], 0xe9f1fb, 2.);
    fs::write(dir.join("console.png"), console.encode_png().unwrap())?;
    let mut mirror = Pixmap::new(72, 72).unwrap();
    shape(
        &mut mirror,
        &[(2., 14.), (2., 4.), (22., 4.), (22., 17.), (12., 17.)],
        0x59ddf6,
        2.,
    );
    shape(
        &mut mirror,
        &[(2., 11.), (6., 12.), (9., 15.), (10., 19.)],
        0xe9f1fb,
        2.,
    );
    shape(
        &mut mirror,
        &[(2., 15.), (5., 16.), (6., 19.)],
        0xe9f1fb,
        2.,
    );
    shape(&mut mirror, &[(1., 19.), (3., 19.)], 0xe9f1fb, 2.);
    fs::write(dir.join("mirror.png"), mirror.encode_png().unwrap())?;
    let mut folder = Pixmap::new(72, 72).unwrap();
    shape(
        &mut folder,
        &[
            (2., 11.),
            (2., 4.),
            (9., 4.),
            (12., 7.),
            (22., 7.),
            (22., 11.),
        ],
        0xe9f1fb,
        2.,
    );
    shape(
        &mut folder,
        &[(2., 11.), (22., 11.), (22., 20.), (2., 20.), (2., 10.)],
        0x59ddf6,
        2.,
    );
    fs::write(dir.join("folder.png"), folder.encode_png().unwrap())?;
    let mut file = Pixmap::new(72, 72).unwrap();
    shape(
        &mut file,
        &[
            (4., 3.),
            (13., 3.),
            (20., 10.),
            (20., 21.),
            (4., 21.),
            (4., 2.),
        ],
        0xa2b4cb,
        2.,
    );
    shape(
        &mut file,
        &[(13., 3.), (13., 10.), (20., 10.)],
        0xe9f1fb,
        2.,
    );
    fs::write(dir.join("file.png"), file.encode_png().unwrap())?;
    let mut pairing = Pixmap::new(72, 72).unwrap();
    let mut links = PathBuilder::new();
    links.move_to(12., 6.);
    links.line_to(14., 4.);
    links.cubic_to(19., -1., 25., 6., 20., 11.);
    links.line_to(18., 13.);
    links.move_to(6., 11.);
    links.line_to(4., 13.);
    links.cubic_to(-1., 18., 5., 25., 10., 20.);
    links.line_to(12., 18.);
    outline(&mut pairing, &links.finish().unwrap(), 0x59ddf6, 2.);
    shape(&mut pairing, &[(8., 16.), (16., 8.)], 0xe9f1fb, 2.);
    fs::write(dir.join("pairing.png"), pairing.encode_png().unwrap())?;

    let mut phone = Pixmap::new(72, 72).unwrap();
    let mut body = PathBuilder::new();
    body.move_to(8., 2.);
    body.line_to(16., 2.);
    body.quad_to(19., 2., 19., 5.);
    body.line_to(19., 19.);
    body.quad_to(19., 22., 16., 22.);
    body.line_to(8., 22.);
    body.quad_to(5., 22., 5., 19.);
    body.line_to(5., 5.);
    body.quad_to(5., 2., 8., 2.);
    body.close();
    outline(&mut phone, &body.finish().unwrap(), 0x59ddf6, 2.);
    shape(&mut phone, &[(9., 18.5), (15., 18.5)], 0xe9f1fb, 1.8);
    fs::write(dir.join("phone.png"), phone.encode_png().unwrap())?;

    let mut shield = Pixmap::new(72, 72).unwrap();
    let mut badge = PathBuilder::new();
    badge.move_to(12., 2.);
    badge.line_to(20., 5.);
    badge.line_to(20., 11.);
    badge.quad_to(20., 18., 12., 22.);
    badge.quad_to(4., 18., 4., 11.);
    badge.line_to(4., 5.);
    badge.close();
    outline(&mut shield, &badge.finish().unwrap(), 0x59ddf6, 2.);
    shape(
        &mut shield,
        &[(8., 11.), (11., 14.), (16., 9.)],
        0xe9f1fb,
        2.,
    );
    fs::write(dir.join("shield.png"), shield.encode_png().unwrap())?;
    fs::write(dir.join("package.png"), package().encode_png().unwrap())?;
    Ok(())
}
