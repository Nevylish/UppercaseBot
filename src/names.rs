const ALTERNATIVE_A: u32 = '𝖠' as u32;
const ALTERNATIVE_Z: u32 = '𝖹' as u32;

pub fn alternative_uppercase(input: &str) -> String {
    input
        .chars()
        .map(|character| match character {
            'A'..='Z' => char::from_u32(ALTERNATIVE_A + character as u32 - 'A' as u32)
                .expect("alternative uppercase letter"),
            ' ' => '-',
            _ => character,
        })
        .collect()
}

pub fn fold(input: &str) -> String {
    input
        .trim_end_matches(' ')
        .chars()
        .map(|character| match character as u32 {
            ALTERNATIVE_A..=ALTERNATIVE_Z => {
                char::from_u32('A' as u32 + character as u32 - ALTERNATIVE_A)
                    .expect("ASCII uppercase letter")
            }
            _ if character == ' ' => '-',
            _ => character,
        })
        .collect()
}

pub fn normalize(input: &str) -> String {
    fold(input).to_lowercase()
}

pub fn channel_query(input: &str) -> String {
    normalize(input.strip_prefix('#').unwrap_or(input))
}

pub fn truncate_utf16(input: &str, limit: usize) -> &str {
    let mut length = 0;
    for (index, character) in input.char_indices() {
        length += character.len_utf16();
        if length > limit {
            return &input[..index];
        }
    }
    input
}

pub fn format_count(number: u64) -> String {
    let digits = number.to_string();
    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            formatted.push('.');
        }
        formatted.push(digit);
    }
    formatted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_every_ascii_capital_and_preserves_other_characters() {
        let alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let alternative = "𝖠𝖡𝖢𝖣𝖤𝖥𝖦𝖧𝖨𝖩𝖪𝖫𝖬𝖭𝖮𝖯𝖰𝖱𝖲𝖳𝖴𝖵𝖶𝖷𝖸𝖹";
        assert_eq!(alternative_uppercase(alphabet), alternative);
        assert_eq!(fold(alternative), alphabet);
        assert_eq!(
            alternative_uppercase(" A SUPER Channel É🦀  "),
            "-𝖠-𝖲𝖴𝖯𝖤𝖱-𝖢hannel-É🦀--"
        );
        assert_eq!(alternative_uppercase("Ab\t9_Z"), "𝖠b\t9_𝖹");
    }

    #[test]
    fn normalizes_existing_names_and_accepts_a_leading_hash() {
        assert_eq!(fold("𝖠  𝖹 É🦀  "), "A--Z-É🦀");
        assert_eq!(channel_query("#𝖠 SUPER Channel "), "a-super-channel");
        assert_eq!(normalize("A\tÉ"), "a\té");
    }

    #[test]
    fn truncates_without_splitting_non_bmp_characters() {
        assert_eq!(truncate_utf16("# 🦀é", 3), "# ");
        assert_eq!(truncate_utf16("# 🦀é", 4), "# 🦀");
    }

    #[test]
    fn formats_member_count_with_dot_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(1_234_567), "1.234.567");
    }
}
