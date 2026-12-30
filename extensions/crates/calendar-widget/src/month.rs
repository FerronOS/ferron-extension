// Both the Settings preview and the two shell surfaces use the same Monday-first grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub title: &'static str,
    pub day: u32,
    offset: u32,
    days: u32,
}

impl Month {
    pub fn new(year: i32, month: u32, day: u32, weekday: u32) -> Self {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        };
        let title = [
            "JANUARY",
            "FEBRUARY",
            "MARCH",
            "APRIL",
            "MAY",
            "JUNE",
            "JULY",
            "AUGUST",
            "SEPTEMBER",
            "OCTOBER",
            "NOVEMBER",
            "DECEMBER",
        ][month as usize - 1];
        Self {
            title,
            day,
            days,
            offset: (weekday + 35 - (day - 1)) % 7,
        }
    }

    pub fn rows(self) -> i32 {
        (self.offset + self.days).div_ceil(7) as i32
    }

    pub fn cells(self, mut draw: impl FnMut(i32, i32, &str, bool)) {
        for (col, name) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
            draw(col as i32, 0, name, false);
        }
        for day in 1..=self.days {
            let i = (self.offset + day - 1) as i32;
            draw(i % 7, 1 + i / 7, &day.to_string(), day == self.day);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calendar_handles_leap_day_and_six_week_months() {
        let feb = Month::new(2024, 2, 29, 3);
        let mut today = None;
        feb.cells(|col, row, _, active| {
            if active {
                today = Some((col, row))
            }
        });
        assert_eq!(today, Some((3, 5)));
        assert_eq!(Month::new(2026, 3, 1, 6).rows(), 6);
        assert_eq!(Month::new(2100, 2, 1, 0).days, 28);
    }
}
