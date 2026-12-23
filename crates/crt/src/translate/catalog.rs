//! Readers for gettext MO and PO files and the lookup over several of them,
//! as BN does it in src/utils/cata_libintl.cpp. No file access here.

use std::collections::HashMap;

use anyhow::{bail, ensure, Context, Result};

/// A plural expression is at most this long, so its tree is small.
const RULE_BYTES: usize = 1024;
/// Brackets and choices nest at most this deep. This protects the stack.
const RULE_DEPTH: usize = 32;
/// BN's limit of the plural forms of a language.
const MAX_FORMS: u64 = 8;
/// Between the context and the msgid in a key.
const CONTEXT: char = '\u{4}';

/// What the data calls something, before translation.
pub(crate) struct Text<'a> {
    pub context: Option<&'a str>,
    pub one: &'a str,
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Or,
    And,
    Eq,
    NotEq,
    GreaterEq,
    Greater,
    LessEq,
    Less,
    Mod,
}

#[derive(Debug)]
enum Rule {
    Number(u64),
    Count,
    Binary(Op, Box<Rule>, Box<Rule>),
    Choice(Box<[Rule; 3]>),
}

struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

impl Parser<'_> {
    fn eat(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start_matches([' ', '\t']);
        let found = self.rest.strip_prefix(token);
        if let Some(rest) = found {
            self.rest = rest;
        }
        found.is_some()
    }

    fn deeper(&mut self) -> Result<()> {
        self.depth += 1;
        ensure!(
            self.depth <= RULE_DEPTH,
            "plural expression nests too deeply"
        );
        Ok(())
    }

    fn choice(&mut self) -> Result<Rule> {
        let test = self.or()?;
        if !self.eat("?") {
            return Ok(test);
        }
        self.deeper()?;
        let yes = self.choice()?;
        ensure!(self.eat(":"), "':' expected in plural expression");
        let no = self.choice()?;
        self.depth -= 1;
        Ok(Rule::Choice(Box::new([test, yes, no])))
    }

    fn or(&mut self) -> Result<Rule> {
        let left = self.and()?;
        if !self.eat("||") {
            return Ok(left);
        }
        Ok(binary(Op::Or, left, self.or()?))
    }

    fn and(&mut self) -> Result<Rule> {
        let left = self.equality()?;
        if !self.eat("&&") {
            return Ok(left);
        }
        Ok(binary(Op::And, left, self.and()?))
    }

    fn equality(&mut self) -> Result<Rule> {
        let left = self.comparison()?;
        let op = if self.eat("==") {
            Op::Eq
        } else if self.eat("!=") {
            Op::NotEq
        } else {
            return Ok(left);
        };
        Ok(binary(op, left, self.comparison()?))
    }

    fn comparison(&mut self) -> Result<Rule> {
        let left = self.remainder()?;
        let op = if self.eat(">=") {
            Op::GreaterEq
        } else if self.eat(">") {
            Op::Greater
        } else if self.eat("<=") {
            Op::LessEq
        } else if self.eat("<") {
            Op::Less
        } else {
            return Ok(left);
        };
        Ok(binary(op, left, self.remainder()?))
    }

    fn remainder(&mut self) -> Result<Rule> {
        let left = self.value()?;
        if !self.eat("%") {
            return Ok(left);
        }
        Ok(binary(Op::Mod, left, self.value()?))
    }

    fn value(&mut self) -> Result<Rule> {
        if self.eat("(") {
            self.deeper()?;
            let inner = self.choice()?;
            ensure!(self.eat(")"), "')' expected in plural expression");
            self.depth -= 1;
            return Ok(inner);
        }
        if self.eat("n") {
            return Ok(Rule::Count);
        }
        let end = self.rest.find(|c: char| !c.is_ascii_digit());
        let (digits, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        let number: u32 = digits
            .parse()
            .context("invalid number or value in plural expression")?;
        self.rest = rest;
        Ok(Rule::Number(number.into()))
    }
}

fn binary(op: Op, left: Rule, right: Rule) -> Rule {
    Rule::Binary(op, Box::new(left), Box::new(right))
}

impl Rule {
    fn parse(text: &str) -> Result<Self> {
        ensure!(text.len() <= RULE_BYTES, "plural expression too long");
        let mut parser = Parser {
            rest: text,
            depth: 0,
        };
        let rule = parser.choice()?;
        ensure!(
            parser.rest.trim_matches([' ', '\t']).is_empty(),
            "text after the plural expression"
        );
        Ok(rule)
    }

    /// Only the needed side is evaluated. None means a division by zero.
    fn eval(&self, n: u64) -> Option<u64> {
        Some(match self {
            Self::Number(value) => *value,
            Self::Count => n,
            Self::Choice(parts) => {
                let [test, yes, no] = &**parts;
                return if test.eval(n)? != 0 {
                    yes.eval(n)
                } else {
                    no.eval(n)
                };
            }
            Self::Binary(Op::Or, a, b) => u64::from(a.eval(n)? != 0 || b.eval(n)? != 0),
            Self::Binary(Op::And, a, b) => u64::from(a.eval(n)? != 0 && b.eval(n)? != 0),
            Self::Binary(Op::Mod, a, b) => {
                let divisor = b.eval(n)?;
                a.eval(n)?.checked_rem(divisor)?
            }
            Self::Binary(op, a, b) => {
                let (a, b) = (a.eval(n)?, b.eval(n)?);
                u64::from(match op {
                    Op::Eq => a == b,
                    Op::NotEq => a != b,
                    Op::GreaterEq => a >= b,
                    Op::Greater => a > b,
                    Op::LessEq => a <= b,
                    Op::Less => a < b,
                    Op::Or | Op::And | Op::Mod => unreachable!("handled above"),
                })
            }
        })
    }
}

/// One message of a file: the key with its context, whether it has a plural,
/// and its forms.
struct Message {
    key: String,
    plural: bool,
    forms: Vec<String>,
}

pub(crate) struct Catalog {
    forms: u64,
    rule: Rule,
    entries: Vec<(String, Vec<String>)>,
}

impl Catalog {
    /// The metadata is the message with the empty key.
    fn build(messages: Vec<Message>) -> Result<Self> {
        let header = messages
            .iter()
            .find(|m| m.key.is_empty())
            .and_then(|m| m.forms.first())
            .context("no metadata entry")?;
        let lines: Vec<&str> = header.split('\n').collect();
        for (name, expected) in [
            ("Content-Type:", "Content-Type: text/plain; charset=UTF-8"),
            (
                "Content-Transfer-Encoding:",
                "Content-Transfer-Encoding: 8bit",
            ),
        ] {
            let line = lines.iter().find(|line| line.starts_with(name));
            ensure!(line == Some(&expected), "expected the header {expected}");
        }
        let (forms, rule) = match lines
            .iter()
            .find_map(|line| line.strip_prefix("Plural-Forms:"))
        {
            None => (2, Rule::parse("n!=1")?),
            Some(value) => plural_header(value)?,
        };
        let mut entries = Vec::with_capacity(messages.len());
        for message in messages {
            if message.key.is_empty() {
                continue;
            }
            ensure!(
                !message.plural || message.forms.len() as u64 == forms,
                "expected {forms} plural forms, got {}",
                message.forms.len()
            );
            // An empty translation is no translation.
            if message.forms.first().is_some_and(|form| !form.is_empty()) {
                entries.push((message.key, message.forms));
            }
        }
        Ok(Self {
            forms,
            rule,
            entries,
        })
    }

    pub fn from_mo(bytes: &[u8]) -> Result<Self> {
        let magic = bytes.get(..4).filter(|_| bytes.len() > 4);
        let little = match magic {
            Some([0xde, 0x12, 0x04, 0x95]) => true,
            Some([0x95, 0x04, 0x12, 0xde]) => false,
            _ => bail!("not a MO file"),
        };
        let word = |offset: u64| -> Result<u64> {
            let start = usize::try_from(offset).context("offset too large")?;
            let end = start.checked_add(4).context("offset too large")?;
            let slice = bytes.get(start..end).context("MO file is truncated")?;
            let array = <[u8; 4]>::try_from(slice).context("MO file is truncated")?;
            Ok(u64::from(if little {
                u32::from_le_bytes(array)
            } else {
                u32::from_be_bytes(array)
            }))
        };
        ensure!(word(4)? == 0, "unsupported MO revision");
        let count = word(8)?;
        let (originals, translations) = (word(12)?, word(16)?);
        ensure!(count > 0, "no metadata entry");
        for table in [originals, translations] {
            ensure!(
                count
                    .checked_mul(8)
                    .and_then(|n| n.checked_add(table))
                    .is_some_and(|end| end <= bytes.len() as u64),
                "string table beyond the end of the file"
            );
        }
        let text = |table: u64, row: u64| -> Result<&str> {
            let at = table + row * 8;
            let (length, offset) = (word(at)?, word(at + 4)?);
            let end = offset + length;
            ensure!(
                end < bytes.len() as u64,
                "string beyond the end of the file"
            );
            // Both fit, because end lies inside the file.
            let (offset, end) = (offset as usize, end as usize);
            ensure!(bytes[end] == 0, "string without a terminator");
            std::str::from_utf8(&bytes[offset..end]).context("MO string is not UTF-8")
        };
        let mut messages = Vec::new();
        for row in 0..count {
            let original = text(originals, row)?;
            let translation = text(translations, row)?;
            if row == 0 {
                ensure!(original.is_empty(), "invalid metadata entry");
                let header = translation.split('\0').next().unwrap_or_default();
                messages.push(Message {
                    key: String::new(),
                    plural: false,
                    forms: vec![header.to_owned()],
                });
                continue;
            }
            let (key, plural) = original
                .split_once('\0')
                .map_or((original, false), |(key, _)| (key, true));
            // Only row 0 is the metadata.
            if key.is_empty() {
                continue;
            }
            messages.push(Message {
                key: key.to_owned(),
                plural,
                forms: translation.split('\0').map(str::to_owned).collect(),
            });
        }
        Self::build(messages)
    }

    /// The same entries as `msgfmt -f` makes: fuzzy entries are used.
    pub fn from_po(text: &str) -> Result<Self> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut po = Po::default();
        for (number, line) in text.lines().enumerate() {
            po.line(line.trim())
                .with_context(|| format!("line {}", number + 1))?;
        }
        po.finish()
            .with_context(|| format!("line {}", text.lines().count()))?;
        Self::build(po.messages)
    }
}

/// The value of `Plural-Forms:`, as BN reads it.
fn plural_header(value: &str) -> Result<(u64, Rule)> {
    let parts: Vec<&str> = value.split(';').collect();
    let [number, expression, _] = parts[..] else {
        bail!("expected Plural-Forms to have 2 ';' characters");
    };
    let number = number
        .strip_prefix(" nplurals=")
        .context("failed to parse Plural-Forms")?;
    // Like std::stoul: the rest after the digits is ignored.
    let number = number.trim_start();
    let number = number.strip_prefix('+').unwrap_or(number);
    let end = number.find(|c: char| !c.is_ascii_digit());
    let forms: u64 = number[..end.unwrap_or(number.len())]
        .parse()
        .context("invalid nplurals")?;
    ensure!(
        (1..=MAX_FORMS).contains(&forms),
        "expected 1-{MAX_FORMS} plural forms, got {forms}"
    );
    let expression = expression
        .strip_prefix(" plural=")
        .context("failed to parse Plural-Forms")?;
    Ok((forms, Rule::parse(expression)?))
}

/// The keyword whose string the next quoted line continues.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Part {
    Context,
    Id,
    Plural,
    Text,
}

#[derive(Default)]
struct Po {
    messages: Vec<Message>,
    seen: std::collections::HashSet<String>,
    context: Option<String>,
    id: Option<String>,
    plural: bool,
    forms: Vec<String>,
    last: Option<Part>,
}

impl Po {
    fn line(&mut self, line: &str) -> Result<()> {
        if line.is_empty() || line.starts_with('#') {
            return Ok(());
        }
        if line.starts_with('"') {
            let more = unquote(line)?;
            let target = match self.last.context("string without a keyword")? {
                Part::Context => self.context.as_mut(),
                Part::Id => self.id.as_mut(),
                // The plural original is no part of the key.
                Part::Plural => return Ok(()),
                Part::Text => self.forms.last_mut(),
            };
            target.context("string without a keyword")?.push_str(&more);
            return Ok(());
        }
        let (word, rest) = line
            .split_once([' ', '\t'])
            .context("keyword without a string")?;
        let string = unquote(rest.trim_start())?;
        // A new entry starts after the translation of the one before.
        if matches!(word, "msgctxt" | "msgid") && self.last == Some(Part::Text) {
            self.finish()?;
        }
        match word {
            "msgctxt" => {
                ensure!(self.last.is_none(), "misplaced msgctxt");
                self.context = Some(string);
                self.last = Some(Part::Context);
            }
            "msgid" => {
                ensure!(
                    matches!(self.last, None | Some(Part::Context)),
                    "misplaced msgid"
                );
                self.id = Some(string);
                self.last = Some(Part::Id);
            }
            "msgid_plural" => {
                ensure!(self.last == Some(Part::Id), "misplaced msgid_plural");
                self.plural = true;
                self.last = Some(Part::Plural);
            }
            "msgstr" => {
                ensure!(self.last == Some(Part::Id), "misplaced msgstr");
                self.forms.push(string);
                self.last = Some(Part::Text);
            }
            _ => {
                let index = word
                    .strip_prefix("msgstr[")
                    .and_then(|w| w.strip_suffix(']'))
                    .context("unknown keyword")?;
                ensure!(
                    self.plural && matches!(self.last, Some(Part::Plural | Part::Text)),
                    "misplaced msgstr[N]"
                );
                ensure!(
                    index.parse() == Ok(self.forms.len()),
                    "msgstr[N] out of order"
                );
                self.forms.push(string);
                self.last = Some(Part::Text);
            }
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        if self.last.is_none() {
            return Ok(());
        }
        ensure!(self.last == Some(Part::Text), "entry without msgstr");
        let id = self.id.take().context("entry without msgid")?;
        let key = match self.context.take() {
            Some(context) => format!("{context}{CONTEXT}{id}"),
            None => id,
        };
        ensure!(self.seen.insert(key.clone()), "duplicate entry {key:?}");
        self.messages.push(Message {
            key,
            plural: std::mem::take(&mut self.plural),
            forms: std::mem::take(&mut self.forms),
        });
        self.last = None;
        Ok(())
    }
}

/// One quoted string of a PO file.
fn unquote(line: &str) -> Result<String> {
    let inner = line
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .context("missing quote")?;
    let mut bytes = Vec::with_capacity(inner.len());
    let mut rest = inner.bytes().peekable();
    while let Some(byte) = rest.next() {
        match byte {
            b'"' => bail!("unescaped quote"),
            b'\\' => {}
            _ => {
                bytes.push(byte);
                continue;
            }
        }
        let escaped = rest.next().context("missing quote")?;
        bytes.push(match escaped {
            b'n' => b'\n',
            b't' => b'\t',
            b'r' => b'\r',
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'v' => 11,
            b'"' | b'\\' => escaped,
            b'0'..=b'7' => {
                let mut value = u32::from(escaped - b'0');
                for _ in 0..2 {
                    let Some(next) = rest.next_if(|b| (b'0'..=b'7').contains(b)) else {
                        break;
                    };
                    value = value * 8 + u32::from(next - b'0');
                }
                u8::try_from(value).context("octal escape too large")?
            }
            b'x' => {
                let mut value: Option<u32> = None;
                while let Some(digit) = rest.peek().and_then(|&b| char::from(b).to_digit(16)) {
                    rest.next();
                    value = Some(value.unwrap_or(0).saturating_mul(16).saturating_add(digit));
                }
                let value = value.context("empty hex escape")?;
                u8::try_from(value).context("hex escape too large")?
            }
            _ => bail!("unknown escape"),
        });
    }
    ensure!(!bytes.contains(&0), "NUL in a string");
    String::from_utf8(bytes).context("string is not UTF-8")
}

/// Several catalogues. The first one with a key wins.
pub(crate) struct Library {
    rules: Vec<(u64, Rule)>,
    entries: HashMap<String, Entry>,
}

struct Entry {
    catalog: usize,
    forms: Vec<String>,
}

impl Library {
    pub fn new(catalogs: Vec<Catalog>) -> Self {
        let mut rules = Vec::with_capacity(catalogs.len());
        let mut entries = HashMap::new();
        for (catalog, one) in catalogs.into_iter().enumerate() {
            rules.push((one.forms, one.rule));
            for (key, forms) in one.entries {
                let entry = Entry { catalog, forms };
                match entries.get_mut(&key) {
                    None => {
                        entries.insert(key, entry);
                    }
                    // BN's one exception: forms replace a single form.
                    Some(Entry { forms: old, .. }) if old.len() > 1 || entry.forms.len() <= 1 => {}
                    Some(old) => *old = entry,
                }
            }
        }
        Self { rules, entries }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `None` is gettext: form 0, and the rule is not evaluated. `Some(n)` is
    /// ngettext. None means that the English text has to do.
    pub fn find(&self, text: &Text, count: Option<u64>) -> Option<&str> {
        let entry = match text.context {
            None => self.entries.get(text.one),
            Some(context) => self.entries.get(&format!("{context}{CONTEXT}{}", text.one)),
        }?;
        let index = count.map_or(0, |n| {
            let (forms, rule) = &self.rules[entry.catalog];
            rule.eval(n).filter(|i| i < forms).unwrap_or(0)
        });
        let form = entry.forms.get(usize::try_from(index).ok()?)?;
        (!form.is_empty()).then_some(form.as_str())
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Every entry with its forms, to compare two libraries.
    #[cfg(test)]
    pub fn table(&self) -> std::collections::BTreeMap<&str, &[String]> {
        let rows = self.entries.iter();
        rows.map(|(key, entry)| (key.as_str(), entry.forms.as_slice()))
            .collect()
    }
}

#[cfg(test)]
mod tests;
