fn percent(total: u64, unused: u64) -> Option<u8> {
    if total == 0 {
        return None;
    }
    Some((100. * total.checked_sub(unused)? as f64 / total as f64).round() as u8)
}

fn ram_percent(info: &str) -> Option<u8> {
    let field = |key: &str| {
        info.lines()
            .find_map(|line| line.strip_prefix(key))?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    };
    percent(field("MemTotal:")?, field("MemAvailable:")?)
}

pub fn sample() -> Option<u8> {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| ram_percent(&s))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ram_uses_available_including_reclaimable_cache() {
        assert_eq!(
            ram_percent("MemTotal: 1000 kB\nMemFree: 40 kB\nMemAvailable: 250 kB"),
            Some(75)
        );
        assert_eq!(ram_percent("MemTotal: 0 kB"), None);
    }
}
