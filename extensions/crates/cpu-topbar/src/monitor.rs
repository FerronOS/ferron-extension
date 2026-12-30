//! Shared CPU and RAM dropdown, adapted from jeganxthan/Ferron#54.
use ferron_themes::ThemeKind;
use ferron_ui::{
    GlassStyle, draw_glass,
    font::Fonts,
    gfx::{Canvas, Color, Rect},
};
use std::{ffi::CString, fs, mem::MaybeUninit};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MountUsage {
    pub mount: &'static str,
    pub used_gib: f32,
    pub total_gib: f32,
    pub percent: u8,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SystemSnapshot {
    pub cpu_percent: Option<u8>,
    pub cpu_freq_ghz: Option<f32>,
    pub cpu_temp_c: Option<f32>,
    pub gpu_percent: Option<u8>,
    pub gpu_freq_mhz: Option<u32>,
    pub gpu_temp_c: Option<f32>,
    pub ram_used_gib: Option<f32>,
    pub ram_total_gib: Option<f32>,
    pub ram_percent: Option<u8>,
    pub storage: Vec<MountUsage>,
}

impl SystemSnapshot {
    pub fn has_gpu(&self) -> bool {
        self.gpu_percent.is_some() || self.gpu_freq_mhz.is_some() || self.gpu_temp_c.is_some()
    }
}

fn read_cpu_freq_ghz() -> Option<f32> {
    let entries = fs::read_dir("/sys/devices/system/cpu").ok()?;
    let mut sum_khz = 0u64;
    let mut count = 0u64;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix("cpu") else {
            continue;
        };
        if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let path = entry.path().join("cpufreq/scaling_cur_freq");
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(khz) = raw.trim().parse::<u64>()
            && khz > 0
        {
            sum_khz += khz;
            count += 1;
        }
    }
    (count > 0).then(|| (sum_khz as f32 / count as f32) / 1_000_000.0)
}

fn read_cpu_temp_c() -> Option<f32> {
    const PREFERRED: &[&str] = &["k10temp", "coretemp", "zenpower", "cpu_thermal", "acpitz"];
    if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
        let mut best: Option<(usize, f32)> = None;
        for entry in entries.flatten() {
            let dir = entry.path();
            let Ok(name) = fs::read_to_string(dir.join("name")) else {
                continue;
            };
            let name = name.trim();
            let Some(rank) = PREFERRED.iter().position(|&p| p == name) else {
                continue;
            };
            if let Ok(raw) = fs::read_to_string(dir.join("temp1_input"))
                && let Ok(mc) = raw.trim().parse::<i64>()
                && mc > 0
            {
                let c = mc as f32 / 1000.0;
                if best.is_none_or(|(r, _)| rank < r) {
                    best = Some((rank, c));
                }
            }
        }
        if let Some((_, c)) = best {
            return Some(c);
        }
    }
    let raw = fs::read_to_string("/sys/class/thermal/thermal_zone0/temp").ok()?;
    let mc = raw.trim().parse::<i64>().ok()?;
    (mc > 0).then(|| mc as f32 / 1000.0)
}

fn read_gpu_metrics() -> (Option<u8>, Option<u32>, Option<f32>) {
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return (None, None, None);
    };
    let mut cards: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.starts_with("card") && n[4..].bytes().all(|b| b.is_ascii_digit())
            })
        })
        .collect();
    cards.sort();

    for card in cards {
        let mut busy = None;
        let mut freq_mhz = None;
        let mut temp_c = None;
        let dev = card.join("device");
        if busy.is_none()
            && let Ok(raw) = fs::read_to_string(dev.join("gpu_busy_percent"))
            && let Ok(pct) = raw.trim().parse::<u8>()
        {
            busy = Some(pct.min(100));
        }

        if freq_mhz.is_none() {
            for candidate in [
                card.join("gt_cur_freq_mhz"),
                card.join("gt/gt0/rps_cur_freq_mhz"),
            ] {
                if let Ok(raw) = fs::read_to_string(candidate)
                    && let Ok(mhz) = raw.trim().parse::<u32>()
                    && mhz > 0
                {
                    freq_mhz = Some(mhz);
                    break;
                }
            }
        }

        if let Ok(hwmons) = fs::read_dir(dev.join("hwmon")) {
            for hw in hwmons.flatten() {
                let dir = hw.path();
                if freq_mhz.is_none()
                    && let Ok(raw) = fs::read_to_string(dir.join("freq1_input"))
                    && let Ok(hz) = raw.trim().parse::<u64>()
                    && hz > 0
                {
                    freq_mhz = Some((hz / 1_000_000) as u32);
                }
                if temp_c.is_none()
                    && let Ok(raw) = fs::read_to_string(dir.join("temp1_input"))
                    && let Ok(mc) = raw.trim().parse::<i64>()
                    && mc > 0
                {
                    temp_c = Some(mc as f32 / 1000.0);
                }
            }
        }
        if busy.is_some() || freq_mhz.is_some() || temp_c.is_some() {
            return (busy, freq_mhz, temp_c);
        }
    }
    (None, None, None)
}

fn read_mount(mount: &'static str) -> Option<(u64, MountUsage)> {
    let cpath = CString::new(mount).ok()?;
    let mut buf = MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: cpath is NUL-terminated and buf is writable for one native statvfs.
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return None;
    }
    // SAFETY: statvfs initialized the structure on success.
    let st = unsafe { buf.assume_init() };
    let frsize = st.f_frsize as u64;
    let total = (st.f_blocks as u64).checked_mul(frsize)?;
    if total == 0 {
        return None;
    }
    let avail = (st.f_bavail as u64).saturating_mul(frsize);
    let used = total.saturating_sub(avail);
    let pct = super::percent(total, avail)?;
    let gib = (1024.0_f64).powi(3);
    Some((
        st.f_fsid as u64,
        MountUsage {
            mount,
            used_gib: (used as f64 / gib) as f32,
            total_gib: (total as f64 / gib) as f32,
            percent: pct,
        },
    ))
}

fn read_storage() -> Vec<MountUsage> {
    let mut out = Vec::new();
    let mut seen_fsid = Vec::new();
    for mount in ["/", "/home"] {
        if let Some((fsid, usage)) = read_mount(mount)
            && !seen_fsid.contains(&fsid)
        {
            seen_fsid.push(fsid);
            out.push(usage);
        }
    }
    out
}

pub fn format_cpu_subtitle(freq_ghz: Option<f32>, temp_c: Option<f32>) -> String {
    match (freq_ghz, temp_c) {
        (Some(ghz), Some(c)) => format!("{ghz:.2} GHz · {c:.0}°C"),
        (Some(ghz), None) => format!("{ghz:.2} GHz"),
        (None, Some(c)) => format!("{c:.0}°C"),
        (None, None) => "Clock & temp unavailable".to_string(),
    }
}

pub fn format_gpu_subtitle(freq_mhz: Option<u32>, temp_c: Option<f32>) -> String {
    match (freq_mhz, temp_c) {
        (Some(mhz), Some(c)) => format!("{mhz} MHz · {c:.0}°C"),
        (Some(mhz), None) => format!("{mhz} MHz"),
        (None, Some(c)) => format!("{c:.0}°C"),
        (None, None) => "Clock & temp unavailable".to_string(),
    }
}

const POPUP_WIDTH: i32 = 320;
const POPUP_PAD: i32 = 8;

pub fn popup_size(snapshot: &SystemSnapshot) -> (i32, i32) {
    let mut height = 56; // top header
    height += 54; // CPU
    if snapshot.has_gpu() {
        height += 54; // GPU
    }
    height += 40; // Memory
    let storage_rows = snapshot.storage.len().max(1) as i32;
    height += 12 + storage_rows * 38;
    height += POPUP_PAD * 2;
    (POPUP_WIDTH, height)
}

fn bar_accent(pct: u8, normal: Color) -> Color {
    if pct >= 85 {
        Color::rgb(248, 72, 68)
    } else if pct >= 65 {
        Color::rgb(245, 173, 45)
    } else {
        normal
    }
}

pub fn draw_popup(
    cv: &mut Canvas<'_>,
    fonts: &mut Fonts,
    snapshot: &SystemSnapshot,
    scale: f32,
    theme: ThemeKind,
) {
    let px = |n: i32| (n as f32 * scale).round() as i32;
    let pad = px(POPUP_PAD);
    let card = Rect::new(pad, pad, cv.w - pad * 2, cv.h - pad * 2);
    let (text, muted, track_color, accent) = match theme {
        ThemeKind::Black => {
            draw_glass(cv, card, 15.0 * scale, &GlassStyle::dark().without_shadow());
            (
                Color::WHITE,
                Color::rgba(255, 255, 255, 188),
                Color::rgba(255, 255, 255, 46),
                Color::rgb(62, 211, 105),
            )
        }
        ThemeKind::White => {
            draw_glass(
                cv,
                card,
                15.0 * scale,
                &GlassStyle::light().without_shadow(),
            );
            (
                Color::rgb(24, 27, 33),
                Color::rgba(24, 27, 33, 175),
                Color::rgba(24, 27, 33, 38),
                Color::rgb(28, 163, 80),
            )
        }
    };

    let left = px(20);
    let width = cv.w - 2 * left;
    let title_sz = px(14) as u16;
    let label_sz = px(12) as u16;
    let sub_sz = px(11) as u16;

    fonts.draw_styled(cv, left, px(30), true, title_sz, text, "System Monitor");
    cv.fill_rect(Rect::new(left, px(40), width, px(1)), track_color);

    let mut y = 58;
    let draw_row = |cv: &mut Canvas<'_>,
                    fonts: &mut Fonts,
                    y: i32,
                    label: &str,
                    value: &str,
                    pct: Option<u8>,
                    subtitle: Option<&str>| {
        fonts.draw_styled(cv, left, px(y), true, label_sz, text, label);
        let vw = fonts.measure_styled(false, label_sz, value).0;
        fonts.draw_styled(cv, left + width - vw, px(y), false, label_sz, text, value);

        let track = Rect::new(left, px(y + 8), width, px(5));
        cv.fill_rounded_rect(track, 2.5 * scale, track_color);
        if let Some(p) = pct {
            let fill = (width as f32 * f32::from(p.min(100)) / 100.0).round() as i32;
            if fill > 0 {
                cv.fill_rounded_rect(
                    Rect::new(left, track.y, fill, track.h),
                    2.5 * scale,
                    bar_accent(p, accent),
                );
            }
        }
        if let Some(sub) = subtitle {
            fonts.draw(cv, left, px(y + 27), sub_sz, muted, sub);
        }
    };

    // CPU
    let cpu_val = snapshot
        .cpu_percent
        .map_or_else(|| "—".to_string(), |p| format!("{p}%"));
    let cpu_sub = format_cpu_subtitle(snapshot.cpu_freq_ghz, snapshot.cpu_temp_c);
    draw_row(
        cv,
        fonts,
        y,
        "CPU",
        &cpu_val,
        snapshot.cpu_percent,
        Some(&cpu_sub),
    );
    y += 54;

    // GPU (when detected)
    if snapshot.has_gpu() {
        let gpu_val = snapshot
            .gpu_percent
            .map_or_else(|| "—".to_string(), |p| format!("{p}%"));
        let gpu_sub = format_gpu_subtitle(snapshot.gpu_freq_mhz, snapshot.gpu_temp_c);
        draw_row(
            cv,
            fonts,
            y,
            "GPU",
            &gpu_val,
            snapshot.gpu_percent,
            Some(&gpu_sub),
        );
        y += 54;
    }

    // Memory
    let mem_val = match (
        snapshot.ram_used_gib,
        snapshot.ram_total_gib,
        snapshot.ram_percent,
    ) {
        (Some(u), Some(t), Some(p)) => format!("{u:.1} / {t:.1} GiB ({p}%)"),
        (_, _, Some(p)) => format!("{p}%"),
        _ => "—".to_string(),
    };
    draw_row(cv, fonts, y, "Memory", &mem_val, snapshot.ram_percent, None);
    y += 38;

    // Divider before storage
    cv.fill_rect(Rect::new(left, px(y - 10), width, px(1)), track_color);
    y += 8;

    if snapshot.storage.is_empty() {
        draw_row(cv, fonts, y, "Storage", "—", None, None);
    } else {
        for m in &snapshot.storage {
            let label = format!("Storage ({})", m.mount);
            let val = format!(
                "{:.0} / {:.0} GiB ({}%)",
                m.used_gib, m.total_gib, m.percent
            );
            draw_row(cv, fonts, y, &label, &val, Some(m.percent), None);
            y += 38;
        }
    }
}

impl SystemSnapshot {
    pub fn read(cpu_percent: Option<u8>) -> Self {
        let (ram_used_gib, ram_total_gib, ram_percent) = ferron_ram_topbar::details()
            .map_or((None, None, None), |(used, total, pct)| {
                (Some(used), Some(total), Some(pct))
            });
        let (gpu_percent, gpu_freq_mhz, gpu_temp_c) = read_gpu_metrics();
        Self {
            cpu_percent,
            cpu_freq_ghz: read_cpu_freq_ghz(),
            cpu_temp_c: read_cpu_temp_c(),
            gpu_percent,
            gpu_freq_mhz,
            gpu_temp_c,
            ram_used_gib,
            ram_total_gib,
            ram_percent,
            storage: read_storage(),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subtitles_and_popup_render_cleanly() {
        assert_eq!(
            format_cpu_subtitle(Some(3.68), Some(57.2)),
            "3.68 GHz · 57°C"
        );
        assert_eq!(
            format_gpu_subtitle(Some(1400), Some(48.0)),
            "1400 MHz · 48°C"
        );

        let snap = SystemSnapshot {
            cpu_percent: Some(32),
            cpu_freq_ghz: Some(3.65),
            cpu_temp_c: Some(57.0),
            gpu_percent: Some(18),
            gpu_freq_mhz: Some(800),
            gpu_temp_c: Some(46.0),
            ram_used_gib: Some(0.9),
            ram_total_gib: Some(5.7),
            ram_percent: Some(16),
            storage: vec![MountUsage {
                mount: "/",
                used_gib: 59.0,
                total_gib: 69.0,
                percent: 86,
            }],
        };
        let (w, h) = popup_size(&snap);
        assert!(w > 200 && h > 180);
        let mut fonts = Fonts::new();
        for theme in [ThemeKind::Black, ThemeKind::White] {
            let mut pixels = vec![0u32; (w * h) as usize];
            let mut cv = Canvas::new(&mut pixels, w, h);
            draw_popup(&mut cv, &mut fonts, &snap, 1.0, theme);
            assert!(cv.blur_rects.len() > 0);
            for row in pixels.chunks_exact(w as usize) {
                assert!(row[..POPUP_PAD as usize].iter().all(|&p| p == 0));
                assert!(row[(w - POPUP_PAD) as usize..].iter().all(|&p| p == 0));
            }
            assert!(pixels.iter().any(|&p| p != 0));
        }
    }
}
