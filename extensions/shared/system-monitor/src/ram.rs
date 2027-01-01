use crate::cpu::percent;

fn ram_details(info: &str) -> Option<(f32, f32, u8)> {
    let field = |key: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    let total = field("MemTotal:")?;
    let available = field("MemAvailable:")?;
    let pct = percent(total, available)?;
    const GIB: f32 = 1024. * 1024.;
    Some(((total - available) as f32 / GIB, total as f32 / GIB, pct))
}

pub fn details() -> Option<(f32, f32, u8)> {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| ram_details(&s))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ram_uses_available_including_reclaimable_cache() {
        assert_eq!(
            ram_details("MemTotal: 1048576 kB\nMemFree: 40 kB\nMemAvailable: 262144 kB"),
            Some((0.75, 1., 75))
        );
        assert_eq!(ram_details("MemTotal: 0 kB"), None);
    }
}
