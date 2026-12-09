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
    let level = percent.unwrap_or(0).clamp(0, 100) as usize / 10 * 10;
    let fill = level / 5;
    let color = match level {
        0..=20 => [255, 90, 80, 255],
        21..=50 => [255, 190, 70, 255],
        _ => [90, 210, 120, 255],
    };
    for y in 0..pixels {
        for x in 0..pixels {
            let body = (2..26).contains(&x) && (8..24).contains(&y);
            let edge = body && (!(4..24).contains(&x) || !(10..22).contains(&y));
            let nub = (26..29).contains(&x) && (13..19).contains(&y);
            let pixel = if (5..5 + fill).contains(&x) && (11..21).contains(&y) {
                color
            } else if edge || nub {
                [255; 4]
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
