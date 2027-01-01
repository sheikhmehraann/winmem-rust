pub fn render_logo_rgba(size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;

    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) / s;
            let ny = (y as f32 + 0.5) / s;

            let color = sample_logo_pixel(nx, ny);
            let idx = ((y * size + x) * 4) as usize;
            buf[idx] = color[0];
            buf[idx + 1] = color[1];
            buf[idx + 2] = color[2];
            buf[idx + 3] = color[3];
        }
    }

    buf
}

fn sample_logo_pixel(x: f32, y: f32) -> [u8; 4] {
    // Outer rounded badge
    let pad = 0.06;
    let rad = 0.18;
    if !in_rounded_rect(x, y, pad, pad, 1.0 - pad, 1.0 - pad, rad) {
        return [0, 0, 0, 0];
    }

    // Accent border ring
    let inner_pad = 0.11;
    let inner_rad = 0.14;
    if !in_rounded_rect(x, y, inner_pad, inner_pad, 1.0 - inner_pad, 1.0 - inner_pad, inner_rad) {
        return [0x00, 0xAE, 0xF7, 0xFF];
    }

    // RAM module PCB body
    let pcb_l = 0.20;
    let pcb_r = 0.80;
    let pcb_t = 0.26;
    let pcb_b = 0.68;

    // Gold edge pins along bottom of PCB
    if y >= pcb_b && y <= 0.77 && x >= 0.23 && x <= 0.77 {
        let notch = (x - 0.50).abs() < 0.04;
        if !notch {
            let pin_slot = ((x - 0.23) * 28.0) as i32;
            if pin_slot % 2 == 0 {
                return [0xF5, 0xB8, 0x00, 0xFF];
            }
        }
    }

    // PCB rectangle with side notches
    if x >= pcb_l && x <= pcb_r && y >= pcb_t && y <= pcb_b {
        let side_notch = (y - 0.47).abs() < 0.045 && (x < 0.24 || x > 0.76);
        if !side_notch {
            // 3 memory IC chips on the PCB
            let in_chip_y = y >= 0.34 && y <= 0.58;
            let in_chip_x = (x >= 0.26 && x <= 0.39)
                || (x >= 0.435 && x <= 0.565)
                || (x >= 0.61 && x <= 0.74);
            if in_chip_y && in_chip_x {
                return [0x14, 0x1A, 0x21, 0xFF];
            }
            return [0x00, 0xAE, 0xF7, 0xFF];
        }
    }

    // Clean sweep / accent bar across bottom-right
    let diag = (x * 0.75 + y) - 1.18;
    if diag.abs() < 0.038 && x >= 0.48 && x <= 0.84 {
        return [0x00, 0xD2, 0x6A, 0xFF];
    }

    // Dark badge background
    [0x1E, 0x24, 0x2B, 0xFF]
}

fn in_rounded_rect(x: f32, y: f32, l: f32, t: f32, r: f32, b: f32, rad: f32) -> bool {
    if x < l || x > r || y < t || y > b {
        return false;
    }
    let cx = if x < l + rad {
        l + rad
    } else if x > r - rad {
        r - rad
    } else {
        return true;
    };
    let cy = if y < t + rad {
        t + rad
    } else if y > b - rad {
        b - rad
    } else {
        return true;
    };
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= rad * rad
}
