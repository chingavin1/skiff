//! M5.3 remote-edit backups: WinSCP-style `<name>.bak-YYYYMMDDHHMMSS`
//! names (UTC). Pure naming helper — callers (the edit-upload path, the
//! sync executor) perform the actual renames.

/// `<name>.bak-YYYYMMDDHHMMSS` for the given unix-millisecond instant.
pub fn backup_name(name: &str, ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let day = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(day);
    format!(
        "{name}.bak-{y:04}{m:02}{d:02}{:02}{:02}{:02}",
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

/// Days-from-epoch -> (year, month, day). Howard Hinnant's `civil_from_days`.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as i64; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as i64; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_zero() {
        assert_eq!(backup_name("notes.txt", 0), "notes.txt.bak-19700101000000");
    }

    #[test]
    fn known_timestamps() {
        // 2000-01-01T00:00:00Z and 2024-02-29T00:00:00Z (leap day).
        assert_eq!(backup_name("f", 946_684_800_000), "f.bak-20000101000000");
        assert_eq!(backup_name("f", 1_709_164_800_000), "f.bak-20240229000000");
    }

    #[test]
    fn time_of_day_and_pre_epoch() {
        // 1969-12-31T11:59:56Z — negative epoch, no panics, correct fields.
        assert_eq!(backup_name("x", -43_204_000), "x.bak-19691231115956");
    }

    #[test]
    fn monotonic_within_day() {
        let a = backup_name("f", 946_684_800_000);
        let b = backup_name("f", 946_684_800_000 + 3_600_000);
        assert!(b > a);
    }
}
