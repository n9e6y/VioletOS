//! International Morse code (ITU-R M.1677-1): the table, text to timed marks, and back.

/// Every character this app sends and reads. The multiplication sign shares X's code, so it is left out.
pub const TABLE: [(char, &str); 51] = [
    ('A', ".-"), ('B', "-..."), ('C', "-.-."), ('D', "-.."), ('E', "."), ('F', "..-."), ('G', "--."),
    ('H', "...."), ('I', ".."), ('J', ".---"), ('K', "-.-"), ('L', ".-.."), ('M', "--"), ('N', "-."),
    ('O', "---"), ('P', ".--."), ('Q', "--.-"), ('R', ".-."), ('S', "..."), ('T', "-"), ('U', "..-"),
    ('V', "...-"), ('W', ".--"), ('X', "-..-"), ('Y', "-.--"), ('Z', "--.."),
    ('0', "-----"), ('1', ".----"), ('2', "..---"), ('3', "...--"), ('4', "....-"), ('5', "....."),
    ('6', "-...."), ('7', "--..."), ('8', "---.."), ('9', "----."),
    ('.', ".-.-.-"), (',', "--..--"), (':', "---..."), ('?', "..--.."), ('\'', ".----."), ('-', "-....-"),
    ('/', "-..-."), ('(', "-.--."), (')', "-.--.-"), ('"', ".-..-."), ('=', "-...-"), ('+', ".-.-."),
    ('@', ".--.-."),
    // Not in the ITU table, but in common use and on the phone's keyboard.
    ('!', "-.-.--"), ('&', ".-..."),
];

/// The ITU error signal: eight dits take back the last word.
pub const ERROR: &str = "........";

/// What stands in the text for a pattern that is no character.
pub const UNKNOWN: char = '*';

pub fn encode(c: char) -> Option<&'static str> {
    let c = c.to_ascii_uppercase();
    TABLE.iter().find(|(k, _)| *k == c).map(|(_, p)| *p)
}

pub fn decode(pattern: &str) -> Option<char> {
    TABLE.iter().find(|(_, p)| *p == pattern).map(|(c, _)| *c)
}

/// A stretch of tone in a message, in units of one dit from the message's start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub from: u64,
    pub to: u64,
    /// Which character of the text (counted in `char`s) it belongs to.
    pub index: usize,
}

/// The tones of `text`: dit 1, dah 3, 1 between marks, 3 between letters, 7 between words.
/// A character with no code is passed over.
pub fn schedule(text: &str) -> Vec<Tone> {
    let mut tones: Vec<Tone> = Vec::new();
    let mut gap = 0;
    for (index, c) in text.chars().enumerate() {
        if c.is_whitespace() {
            if !tones.is_empty() {
                gap = 7;
            }
            continue;
        }
        let Some(pattern) = encode(c) else { continue };
        for mark in pattern.chars() {
            let from = tones.last().map_or(0, |t| t.to) + gap;
            tones.push(Tone { from, to: from + if mark == '-' { 3 } else { 1 }, index });
            gap = 1;
        }
        gap = 3;
    }
    tones
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_survives_encoding_and_decoding() {
        for (c, pattern) in TABLE {
            assert_eq!(encode(c), Some(pattern));
            assert_eq!(decode(pattern), Some(c), "{pattern} is read as one character only");
            assert_eq!(encode(c.to_ascii_lowercase()), Some(pattern));
        }
        assert_eq!(decode(ERROR), None);
        assert_eq!(decode(""), None);
        assert_eq!(encode('é'), None);
    }

    #[test]
    fn known_codes_are_the_standard_ones() {
        let sent: Vec<_> = "SOS CQ 73?".chars().filter_map(encode).collect();
        assert_eq!(sent, ["...", "---", "...", "-.-.", "--.-", "--...", "...--", "..--.."]);
    }

    /// PARIS is the word that defines the speed: 50 units with the 7 that follow it.
    #[test]
    fn paris_is_fifty_units() {
        assert_eq!(schedule("PARIS").last().unwrap().to, 43);
        let two = schedule("paris  paris");
        assert_eq!(two.iter().find(|t| t.index == 7).unwrap().from, 50);
        assert_eq!(two.last().unwrap().to, 93);
    }

    #[test]
    fn spaces_at_the_ends_and_unknown_characters_send_nothing() {
        assert!(schedule("  é ").is_empty());
        assert_eq!(schedule(" E "), [Tone { from: 0, to: 1, index: 1 }]);
        // the unknown character leaves the ordinary gap between its neighbours
        assert_eq!(schedule("EéE")[1], Tone { from: 4, to: 5, index: 2 });
    }
}
