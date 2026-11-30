// 职责：对文件名做忽略大小写的数字感知比较。
// 输入：两个 UTF-8 文件名。
// 输出：稳定偏序；大小写及等值数字的变体由上层素材 ID 决胜。
use std::cmp::Ordering;

pub(super) fn compare(left: &str, right: &str) -> Ordering {
    let left = left.to_lowercase();
    let right = right.to_lowercase();
    let (mut a, mut b) = (left.as_bytes(), right.as_bytes());
    while let (Some(&x), Some(&y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (na, rest_a) = digits(a);
            let (nb, rest_b) = digits(b);
            let order = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
            if order != Ordering::Equal {
                return order;
            }
            (a, b) = (rest_a, rest_b);
        } else {
            if x != y {
                return x.cmp(&y);
            }
            (a, b) = (&a[1..], &b[1..]);
        }
    }
    a.len().cmp(&b.len())
}

fn digits(bytes: &[u8]) -> (&[u8], &[u8]) {
    let end = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    let significant = bytes[..end].iter().take_while(|&&b| b == b'0').count();
    (&bytes[significant..end], &bytes[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digit_runs_case_and_unicode() {
        for (a, b) in [
            ("a2", "a10"),
            ("File 9", "file 10"),
            ("", "0"),
            ("2", "10"),
            ("A9", "中文1"),
            ("中文9", "中文10"),
            ("x002z1", "x2z3"),
            ("x0a", "x000b"),
        ] {
            assert_eq!(compare(a, b), Ordering::Less, "{a} < {b}");
            assert_eq!(compare(b, a), Ordering::Greater);
        }
        assert_eq!(compare("FILE 0009", "file 9"), Ordering::Equal);
        assert_eq!(compare("Ä0", "ä000"), Ordering::Equal);
        assert_eq!(
            compare(&"9".repeat(256), &format!("1{}", "0".repeat(256))),
            Ordering::Less
        );
    }
}
