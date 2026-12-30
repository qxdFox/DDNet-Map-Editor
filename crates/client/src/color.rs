//! Colors as DDNet writes them: names, `$RRGGBB`, or a number with hue, saturation and lightness

/// Red, green and blue of a number with a byte for each of hue, saturation and lightness
pub fn unpack(packed: u32) -> [u8; 3] {
    let [_, h, s, l] = packed.to_be_bytes().map(|b| b as f32 / 255.0);
    let strength = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h * 12.0) % 12.0;
        let value = l - strength * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (value * 255.0).round() as u8
    })
}

fn pack([r, g, b]: [f32; 3]) -> u32 {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (sum, range) = (max + min, max - min);
    let l = sum / 2.0;
    let s = match range == 0.0 {
        true => 0.0,
        false => range / (1.0 - (2.0 * l - 1.0).abs()),
    };
    let h = if range == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / range).rem_euclid(6.0)
    } else if max == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    let [h, s, l] = [h / 6.0, s, l].map(|v| (v * 255.0).round() as u32);
    h << 16 | s << 8 | l
}

/// Splits a text at the color codes of Entity Client, which are not part of the result: `&35` is a
/// hue from 00 to 99, a third digit is the saturation, and `&x` goes back to the normal color.
pub fn color_codes(text: &str) -> Vec<(Option<[u8; 3]>, &str)> {
    let mut parts = vec![];
    let (mut color, mut start) = (None, 0);
    for (i, _) in text.match_indices('&') {
        let code = &text.as_bytes()[i + 1..];
        let digits = code.iter().take(3).take_while(|b| b.is_ascii_digit());
        let digits: Vec<_> = digits.map(|b| (b - b'0') as f32).collect();
        let (next, length) = match digits[..] {
            _ if code.first() == Some(&b'x') => (None, 1),
            [a, b] => (Some(bright((a * 10.0 + b) / 100.0, 1.0)), 2),
            [a, b, s] => (Some(bright((a * 10.0 + b) / 100.0, s / 10.0)), 3),
            _ => continue,
        };
        parts.push((color, &text[start..i]));
        (color, start) = (next, i + 1 + length);
    }
    parts.push((color, &text[start..]));
    parts.retain(|p| !p.1.is_empty());
    parts
}

/// The brightest color with a hue and saturation
fn bright(hue: f32, saturation: f32) -> [u8; 3] {
    [5.0, 3.0, 1.0].map(|n| {
        let k = (n + hue * 6.0) % 6.0;
        let value = 1.0 - saturation * k.min(4.0 - k).clamp(0.0, 1.0);
        (value * 255.0).round() as u8
    })
}

pub fn parse(text: &str) -> Option<u32> {
    if let Some(hex) = text.strip_prefix('$') {
        let value = u32::from_str_radix(hex, 16).ok()?;
        let digit = |i: u32| (value >> (4 * i) & 15) as f32 / 15.0;
        let byte = |i: u32| (value >> (8 * i) & 255) as f32 / 255.0;
        return Some(match hex.len() {
            3 => pack([digit(2), digit(1), digit(0)]),
            4 => pack([digit(3), digit(2), digit(1)]),
            6 => pack([byte(2), byte(1), byte(0)]),
            8 => pack([byte(3), byte(2), byte(1)]),
            _ => return None,
        });
    }
    if let Ok(number) = text.parse::<i64>() {
        return Some(number as u32);
    }
    Some(pack(match text.to_ascii_lowercase().as_str() {
        "red" => [1.0, 0.0, 0.0],
        "yellow" => [1.0, 1.0, 0.0],
        "green" => [0.0, 1.0, 0.0],
        "cyan" => [0.0, 1.0, 1.0],
        "blue" => [0.0, 0.0, 1.0],
        "magenta" => [1.0, 0.0, 1.0],
        "white" => [1.0; 3],
        "gray" => [0.5; 3],
        "black" => [0.0; 3],
        _ => return None,
    }))
}
