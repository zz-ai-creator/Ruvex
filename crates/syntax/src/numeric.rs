//! Only the scanner recognizes numeric separators. Runtime strings never do.
use super::{Error, ErrorKind, Form, Parser};

impl Parser<'_> {
    fn digits(&mut self, radix: u32) -> Result<(), Error> {
        let valid = |b: &u8| char::from(*b).is_digit(radix);
        let bytes = self.s.as_bytes();
        loop {
            if !bytes.get(self.pos).is_some_and(valid) {
                return Err(self.error(ErrorKind::InvalidToken));
            }
            while bytes.get(self.pos).is_some_and(valid) {
                self.pos += 1;
            }
            if !self.take("_") {
                return Ok(());
            }
        }
    }
    pub(super) fn numeric_token(&mut self) -> Result<Form, Error> {
        let radix = match self.tail().as_bytes() {
            [b'0', b'b' | b'B', ..] => 2,
            [b'0', b'o' | b'O', ..] => 8,
            [b'0', b'x' | b'X', ..] => 16,
            _ => 10,
        };
        let mut integer = true;
        if radix != 10 {
            self.pos += 2;
            self.digits(radix)?;
        } else {
            let fraction_only = self.tail().starts_with('.');
            if self.take("0") {
                if self.tail().starts_with('_') {
                    return Err(self.error(ErrorKind::InvalidToken));
                }
                if self
                    .s
                    .as_bytes()
                    .get(self.pos)
                    .is_some_and(u8::is_ascii_digit)
                {
                    if self.strict {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                    // Annex B leading-zero integers never admit separators
                    // or a BigInt suffix. A digit 8 or 9 selects decimal.
                    let mut octal = true;
                    while let Some(&d @ b'0'..=b'9') = self.s.as_bytes().get(self.pos) {
                        octal &= d < b'8';
                        self.pos += 1;
                    }
                    if self.tail().starts_with(['_', 'n'])
                        || (octal && super::identifier::follows_number(self.tail()))
                    {
                        return Err(self.error(ErrorKind::InvalidToken));
                    }
                    if octal {
                        return Ok(Form::Numeric {
                            radix: 8,
                            bigint: false,
                        });
                    }
                }
            } else if !fraction_only {
                self.digits(10)?;
            }
            if self.take(".") {
                integer = false;
                if fraction_only
                    || self
                        .s
                        .as_bytes()
                        .get(self.pos)
                        .is_some_and(u8::is_ascii_digit)
                {
                    self.digits(10)?;
                }
            }
            if self.take("e") || self.take("E") {
                integer = false;
                if !self.take("-") {
                    self.take("+");
                }
                self.digits(10)?;
            }
        }
        let bigint = integer && self.take("n");
        if super::identifier::follows_number(self.tail()) {
            return Err(self.error(ErrorKind::InvalidToken));
        }
        Ok(Form::Numeric { radix, bigint })
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse;
    #[test]
    fn numeric_boundaries() {
        for s in [
            "1n",
            "0n",
            "10_000n",
            "0xff_FFn",
            "0O7_1n",
            "0B01_00n",
            "1.2_3e+1_0",
            ".01",
            "0.1e3",
            "0xF",
        ] {
            assert!(parse(s).is_ok(), "{s}");
        }
        for s in [
            "1.0n", "1e3n", "0_1n", "00n", "01n", "1_n", "1n1", "1nn", "0x_n", "0b2n", "0o8n",
            "0xn", "1__0n", "0x1_n", "0b_11", "1._1", "1e_1", "._2",
        ] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
}
