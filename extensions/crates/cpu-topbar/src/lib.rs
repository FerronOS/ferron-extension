pub mod monitor;
fn cpu_ticks(stat: &str) -> Option<(u64, u64)> {
    let mut fields = stat.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // Guest and guest_nice are already included in user and nice.
    let mut ticks = [0u64; 8];
    for tick in &mut ticks {
        *tick = fields.next()?.parse().ok()?;
    }
    Some((ticks.iter().sum(), ticks[3] + ticks[4]))
}

fn percent(total: u64, unused: u64) -> Option<u8> {
    if total == 0 {
        return None;
    }
    Some((100. * total.checked_sub(unused)? as f64 / total as f64).round() as u8)
}

#[derive(Default)]
pub struct Cpu {
    previous: Option<(u64, u64)>,
}
impl Cpu {
    pub fn sample(&mut self) -> Option<u8> {
        self.sample_cpu(
            std::fs::read_to_string("/proc/stat")
                .ok()
                .and_then(|s| cpu_ticks(&s)),
        )
    }
    fn sample_cpu(&mut self, ticks: Option<(u64, u64)>) -> Option<u8> {
        let previous = std::mem::replace(&mut self.previous, ticks)?;
        let (total, idle) = ticks?;
        percent(
            total.checked_sub(previous.0)?,
            idle.checked_sub(previous.1)?,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_uses_interval_and_excludes_guest_and_iowait() {
        let mut usage = Cpu::default();
        assert_eq!(
            usage.sample_cpu(cpu_ticks("cpu 10 0 0 90 0 0 0 0 5 0")),
            None
        );
        assert_eq!(
            usage.sample_cpu(cpu_ticks("cpu 35 0 0 150 15 0 0 0 10 0")),
            Some(25)
        );
        assert_eq!(usage.sample_cpu(Some((1, 0))), None);
    }
}
