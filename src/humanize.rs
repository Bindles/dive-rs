//! Byte formatting and parsing that matches `github.com/dustin/go-humanize`.

const SIZES: [&str; 7] = ["B", "kB", "MB", "GB", "TB", "PB", "EB"];
const BASE: f64 = 1000.0;

/// `humanize.Bytes`: SI units, one decimal below 10, no decimal at 10 or more.
pub fn bytes(s: u64) -> String {
    if s < 10 {
        return format!("{s} B");
    }
    let e = ((s as f64).ln() / BASE.ln()).floor();
    let e = if e < 0.0 { 0 } else { e as usize };
    let e = e.min(SIZES.len() - 1);
    let suffix = SIZES[e];
    let val = ((s as f64) / BASE.powi(e as i32) * 10.0 + 0.5).floor() / 10.0;
    if val < 10.0 {
        format!("{val:.1} {suffix}")
    } else {
        format!("{val:.0} {suffix}")
    }
}

/// `humanize.ParseBytes`. Returns the error text of the Go function on failure.
pub fn parse_bytes(s: &str) -> Result<u64, String> {
    let mut last_digit = 0usize;
    let mut has_comma = false;
    for (i, r) in s.char_indices() {
        if r.is_ascii_digit() || r == '.' || r == ',' {
            if r == ',' {
                has_comma = true;
            }
            last_digit = i + r.len_utf8();
        } else {
            break;
        }
    }
    let mut num = s[..last_digit].to_string();
    if has_comma {
        num = num.replace(',', "");
    }
    let f: f64 = num
        .parse()
        .map_err(|_| format!("strconv.ParseFloat: parsing \"{num}\": invalid syntax"))?;
    let extra = s[last_digit..].trim().to_lowercase();
    let mult: u64 = match extra.as_str() {
        "b" | "" => 1,
        "kib" | "ki" => 1024,
        "kb" | "k" => 1_000,
        "mib" | "mi" => 1024u64.pow(2),
        "mb" | "m" => 1_000_000,
        "gib" | "gi" => 1024u64.pow(3),
        "gb" | "g" => 1_000_000_000,
        "tib" | "ti" => 1024u64.pow(4),
        "tb" | "t" => 1_000_000_000_000,
        "pib" | "pi" => 1024u64.pow(5),
        "pb" | "p" => 1_000_000_000_000_000,
        "eib" | "ei" => 1024u64.pow(6),
        "eb" | "e" => 1_000_000_000_000_000_000,
        _ => return Err(format!("unhandled size name: {extra}")),
    };
    let f = f * mult as f64;
    if f >= u64::MAX as f64 {
        return Err(format!("too large: {s}"));
    }
    Ok(f as u64)
}

/// `github.com/cespare/xxhash/v2` (XXH64, seed 0), used for content equality.
pub fn xxh64(data: &[u8]) -> u64 {
    const P1: u64 = 11400714785074694791;
    const P2: u64 = 14029467366897019727;
    const P3: u64 = 1609587929392839161;
    const P4: u64 = 9650029242287828579;
    const P5: u64 = 2870177450012600261;

    fn round(acc: u64, input: u64) -> u64 {
        acc.wrapping_add(input.wrapping_mul(P2))
            .rotate_left(31)
            .wrapping_mul(P1)
    }
    fn merge_round(acc: u64, val: u64) -> u64 {
        let v = round(0, val);
        (acc ^ v).wrapping_mul(P1).wrapping_add(P4)
    }
    fn read64(b: &[u8]) -> u64 {
        u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
    }
    fn read32(b: &[u8]) -> u32 {
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    let len = data.len() as u64;
    let mut i = 0usize;
    let mut h: u64;
    if data.len() >= 32 {
        let mut v1 = P1.wrapping_add(P2);
        let mut v2 = P2;
        let mut v3 = 0u64;
        let mut v4 = 0u64.wrapping_sub(P1);
        while i + 32 <= data.len() {
            v1 = round(v1, read64(&data[i..i + 8]));
            v2 = round(v2, read64(&data[i + 8..i + 16]));
            v3 = round(v3, read64(&data[i + 16..i + 24]));
            v4 = round(v4, read64(&data[i + 24..i + 32]));
            i += 32;
        }
        h = v1
            .rotate_left(1)
            .wrapping_add(v2.rotate_left(7))
            .wrapping_add(v3.rotate_left(12))
            .wrapping_add(v4.rotate_left(18));
        h = merge_round(h, v1);
        h = merge_round(h, v2);
        h = merge_round(h, v3);
        h = merge_round(h, v4);
    } else {
        h = P5;
    }
    h = h.wrapping_add(len);
    while i + 8 <= data.len() {
        let k = round(0, read64(&data[i..i + 8]));
        h ^= k;
        h = h.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
        i += 8;
    }
    if i + 4 <= data.len() {
        let k = read32(&data[i..i + 4]) as u64;
        h ^= k.wrapping_mul(P1);
        h = h.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
        i += 4;
    }
    while i < data.len() {
        h ^= (data[i] as u64).wrapping_mul(P5);
        h = h.rotate_left(11).wrapping_mul(P1);
        i += 1;
    }
    h ^= h >> 33;
    h = h.wrapping_mul(P2);
    h ^= h >> 29;
    h = h.wrapping_mul(P3);
    h ^= h >> 32;
    h
}
