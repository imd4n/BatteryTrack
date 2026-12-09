use eframe::egui::IconData;

pub fn window_icon() -> IconData {
    let image = image::load_from_memory_with_format(
        include_bytes!("../Assets/app.ico"),
        image::ImageFormat::Ico,
    )
    .expect("embedded BatteryTrack icon is valid")
    .into_rgba8();
    let (width, height) = image.dimensions();
    IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

pub const SIZE: u32 = 32;

pub fn battery_rgba(percent: Option<i32>) -> Vec<u8> {
    let pixels = SIZE as usize;
    let mut image = Vec::with_capacity(pixels * pixels * 4);
    let fill = percent.unwrap_or(0).clamp(0, 100) as usize * 18 / 100;
    let color = match percent {
        Some(0..=20) => [255, 90, 80, 255],
        Some(21..=50) => [255, 190, 70, 255],
        _ => [90, 210, 120, 255],
    };
    for y in 0..pixels {
        for x in 0..pixels {
            let body = (3..25).contains(&x) && (9..23).contains(&y);
            let edge = body && (!(5..23).contains(&x) || !(11..21).contains(&y));
            let nub = (25..29).contains(&x) && (13..19).contains(&y);
            let pixel = if edge || nub {
                [210, 216, 225, 255]
            } else if (5..5 + fill).contains(&x) && (11..21).contains(&y) {
                color
            } else if body {
                [38, 42, 48, 255]
            } else {
                [0; 4]
            };
            image.extend_from_slice(&pixel);
        }
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_fill_grows_and_outside_is_transparent() {
        let count = |level| {
            let image = battery_rgba(level);
            assert_eq!(image.len(), (SIZE * SIZE * 4) as usize);
            assert_eq!(&image[..4], &[0; 4]);
            image
                .chunks_exact(4)
                .filter(|pixel| pixel[1] == 210)
                .count()
        };
        assert_eq!(count(None), 0);
        assert!(count(Some(100)) > count(Some(70)));
    }
}
