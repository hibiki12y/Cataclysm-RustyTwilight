//! One pass over the text of a data file. It finds the records, their types
//! and their members without building a JSON tree, so that each catalog only
//! decodes the parts that it uses.
//!
//! The scanner is stricter than JSON. It gives up on anything that a later
//! decoder could refuse (a half surrogate, a huge number, a record without a
//! type), and the caller then takes the ordinary way through `serde_json`.
//! Errors and unusual files keep their messages and their order this way.

use std::{fmt, marker::PhantomData};

use anyhow::Result;
use serde::de::{
    value::{MapAccessDeserializer, MapDeserializer},
    IntoDeserializer, MapAccess, Visitor,
};
use serde::{forward_to_deserialize_any, Deserialize, Deserializer};
use serde_json::{Map, Value};

/// Deeper values are left to `serde_json`, which stops at 128 levels.
const MAX_DEPTH: u32 = 60;

#[derive(Clone, Copy, Debug, Default)]
struct Span {
    start: u32,
    end: u32,
}

#[derive(Clone, Copy, Debug)]
struct Member {
    key: Span,
    value: Span,
}

/// `inner` are the members of the map in "object" of a mapgen record. They
/// follow the members of the record itself.
#[derive(Clone, Copy, Debug)]
struct Row {
    kind: Span,
    text: Span,
    members: u32,
    inner: u32,
    end: u32,
}

/// Neighbouring records of the same type, up to the row before `end`.
#[derive(Clone, Copy, Debug)]
struct Run {
    kind: Span,
    end: u32,
}

/// A complete data file, split into its records.
#[derive(Debug, Default)]
pub(crate) struct Records {
    text: String,
    rows: Vec<Row>,
    runs: Vec<Run>,
    members: Vec<Member>,
}

#[derive(Clone, Copy)]
pub(crate) struct Record<'a> {
    file: &'a Records,
    row: &'a Row,
}

impl Records {
    /// Return the text unchanged if `serde_json` has to look at it.
    pub(crate) fn split(text: String) -> std::result::Result<Self, String> {
        let mut scan = Scanner::new(&text);
        if scan.file().is_none() {
            return Err(text);
        }
        let Scanner {
            rows,
            runs,
            mut members,
            ..
        } = scan;
        members.shrink_to_fit();
        Ok(Self {
            text,
            rows,
            runs,
            members,
        })
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = Record<'_>> {
        self.rows.iter().map(|row| Record { file: self, row })
    }

    pub(crate) fn get(&self, index: usize) -> Option<Record<'_>> {
        self.rows.get(index).map(|row| Record { file: self, row })
    }

    /// All records of these types, in the order of the file.
    pub(crate) fn of<'a>(&'a self, kinds: &'a [&str]) -> impl Iterator<Item = Record<'a>> {
        let mut start = 0;
        let rows = self.runs.iter().map(move |run| {
            let from = std::mem::replace(&mut start, run.end as usize);
            (self.part(run.kind), from..start)
        });
        rows.filter(|(kind, _)| kinds.contains(kind))
            .flat_map(|(_, rows)| &self.rows[rows])
            .map(|row| Record { file: self, row })
    }

    fn part(&self, span: Span) -> &str {
        &self.text[span.start as usize..span.end as usize]
    }

    /// The last of several equal keys counts, as in a decoded JSON object.
    fn find(&self, from: u32, to: u32, key: &str) -> Option<&str> {
        self.members[from as usize..to as usize]
            .iter()
            .rfind(|m| self.part(m.key) == key)
            .map(|m| self.part(m.value))
    }
}

impl<'a> Record<'a> {
    pub(crate) fn kind(self) -> &'a str {
        self.file.part(self.row.kind)
    }

    pub(crate) fn text(self) -> &'a str {
        self.file.part(self.row.text)
    }

    /// The JSON text of one member.
    pub(crate) fn get(self, key: &str) -> Option<&'a str> {
        self.file.find(self.row.members, self.row.inner, key)
    }

    /// The JSON text of one member of the map in "object".
    pub(crate) fn inner(self, key: &str) -> Option<&'a str> {
        self.file.find(self.row.inner, self.row.end, key)
    }

    pub(crate) fn keys(self) -> impl Iterator<Item = &'a str> {
        self.file.members[self.row.members as usize..self.row.inner as usize]
            .iter()
            .map(move |m| self.file.part(m.key))
    }

    pub(crate) fn inner_keys(self) -> impl Iterator<Item = &'a str> {
        self.file.members[self.row.inner as usize..self.row.end as usize]
            .iter()
            .map(move |m| self.file.part(m.key))
    }

    pub(crate) fn value(self) -> Result<Value> {
        Ok(serde_json::from_str(self.text())?)
    }

    /// Decode the members of a typed record that `keep` accepts. An error only
    /// means that the caller has to decode the whole text.
    pub(crate) fn typed<T: Deserialize<'a>>(
        self,
        keep: impl Fn(&str) -> bool,
    ) -> serde_json::Result<T> {
        let file = self.file;
        let members = &file.members[self.row.members as usize..self.row.inner as usize];
        T::deserialize(MapDeserializer::new(members.iter().filter_map(|m| {
            let key = file.part(m.key);
            keep(key).then(|| (key, Text(file.part(m.value))))
        })))
    }

    /// Decode a record without the members that the caller never reads.
    pub(crate) fn pick(self, keep: impl Fn(&str) -> bool) -> Result<Value> {
        self.decode(self.row.members, self.row.inner, keep)
    }

    pub(crate) fn pick_inner(self, keep: impl Fn(&str) -> bool) -> Result<Value> {
        self.decode(self.row.inner, self.row.end, keep)
    }

    fn decode(self, from: u32, to: u32, keep: impl Fn(&str) -> bool) -> Result<Value> {
        let mut object = Map::new();
        for m in &self.file.members[from as usize..to as usize] {
            let key = self.file.part(m.key);
            if keep(key) {
                object.insert(
                    key.to_owned(),
                    serde_json::from_str(self.file.part(m.value))?,
                );
            }
        }
        Ok(Value::Object(object))
    }
}

/// The JSON text of one value.
struct Text<'a>(&'a str);

impl<'a> IntoDeserializer<'a, serde_json::Error> for Text<'a> {
    type Deserializer = Self;

    fn into_deserializer(self) -> Self {
        self
    }
}

impl<'de> Deserializer<'de> for Text<'de> {
    type Error = serde_json::Error;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> serde_json::Result<V::Value> {
        serde_json::Deserializer::from_str(self.0).deserialize_any(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> serde_json::Result<V::Value> {
        serde_json::Deserializer::from_str(self.0).deserialize_option(visitor)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> serde_json::Result<V::Value> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> serde_json::Result<V::Value> {
        serde_json::Deserializer::from_str(self.0).deserialize_enum(name, variants, visitor)
    }

    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> serde_json::Result<V::Value> {
        visitor.visit_unit()
    }

    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier
    }
}

/// A structure that only an object can spell. A derived decoder also accepts
/// an array with the values of the fields, which the general readers refuse.
pub(crate) struct Object<T>(pub(crate) T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> std::result::Result<Self, D::Error> {
        struct Members<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Members<T> {
            type Value = Object<T>;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        input.deserialize_map(Members(PhantomData))
    }
}

/// Every method returns None where the ordinary decoder has to take over.
struct Scanner<'a> {
    text: &'a [u8],
    at: usize,
    rows: Vec<Row>,
    runs: Vec<Run>,
    members: Vec<Member>,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text: text.as_bytes(),
            at: 0,
            rows: Vec::new(),
            runs: Vec::new(),
            // The usual data has a member every forty bytes.
            members: Vec::with_capacity(text.len() / 32),
        }
    }

    fn file(&mut self) -> Option<()> {
        u32::try_from(self.text.len()).ok()?;
        let mut inner = Vec::new();
        if self.peek()? != b'[' {
            self.record(&mut inner)?;
        } else {
            self.at += 1;
            if self.peek()? == b']' {
                self.at += 1;
            } else {
                loop {
                    self.record(&mut inner)?;
                    match self.next()? {
                        b',' => {}
                        b']' => break,
                        _ => return None,
                    }
                }
            }
        }
        // Only white space may follow.
        self.peek().is_none().then_some(())
    }

    fn record(&mut self, inner: &mut Vec<Member>) -> Option<()> {
        self.peek()?;
        let from = self.at;
        let mut members = std::mem::take(&mut self.members);
        let start = members.len();
        inner.clear();
        self.object(&mut members, Some(inner))?;
        let mut types = members[start..]
            .iter()
            .filter(|m| self.part(m.key) == b"type");
        let kind = types.next()?.value;
        let [b'"', name @ .., b'"'] = self.part(kind) else {
            return None;
        };
        if types.next().is_some() || name.contains(&b'\\') {
            return None;
        }
        let middle = members.len();
        if name == b"mapgen" {
            members.append(inner);
        }
        let kind = Span {
            start: kind.start + 1,
            end: kind.end - 1,
        };
        let end = self.rows.len() as u32 + 1;
        match self.runs.last() {
            Some(run) if self.part(run.kind) == name => {
                self.runs.last_mut()?.end = end;
            }
            _ => self.runs.push(Run { kind, end }),
        }
        self.rows.push(Row {
            kind,
            text: self.span(from),
            members: start as u32,
            inner: middle as u32,
            end: members.len() as u32,
        });
        self.members = members;
        Some(())
    }

    /// Append the members of one object. Those of the last map in "object" go
    /// to `nested`.
    fn object(
        &mut self,
        members: &mut Vec<Member>,
        mut nested: Option<&mut Vec<Member>>,
    ) -> Option<()> {
        if self.next()? != b'{' {
            return None;
        }
        if self.peek()? == b'}' {
            self.at += 1;
            return Some(());
        }
        loop {
            let key = self.key()?;
            // An escaped key could spell a name that the catalogs look for.
            if self.part(key).contains(&b'\\') {
                return None;
            }
            let first = self.peek()?;
            let from = self.at;
            match nested.as_deref_mut() {
                Some(list) if self.part(key) == b"object" => {
                    list.clear();
                    if first == b'{' {
                        self.object(list, None)?;
                    } else {
                        self.value()?;
                    }
                }
                _ => self.value()?,
            }
            let value = self.span(from);
            members.push(Member { key, value });
            match self.next()? {
                b',' => {}
                b'}' => return Some(()),
                _ => return None,
            }
        }
    }

    fn part(&self, span: Span) -> &'a [u8] {
        &self.text[span.start as usize..span.end as usize]
    }

    fn span(&self, start: usize) -> Span {
        Span {
            start: start as u32,
            end: self.at as u32,
        }
    }

    /// Skip white space without consuming the byte after it.
    fn peek(&mut self) -> Option<u8> {
        loop {
            let byte = *self.text.get(self.at)?;
            if !matches!(byte, b' ' | b'\n' | b'\t' | b'\r') {
                return Some(byte);
            }
            self.at += 1;
        }
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    /// A quoted key and its colon. The span excludes the quotes.
    fn key(&mut self) -> Option<Span> {
        if self.next()? != b'"' {
            return None;
        }
        let start = self.at;
        self.string()?;
        let mut key = self.span(start);
        key.end -= 1;
        (self.next()? == b':').then_some(key)
    }

    /// One complete value of any depth. The stack has one bit for each level.
    fn value(&mut self) -> Option<()> {
        let mut depth = 0;
        let mut objects = 0_u64;
        loop {
            match self.next()? {
                b'"' => self.string()?,
                open @ (b'{' | b'[') => {
                    if self.peek()? == open + 2 {
                        self.at += 1;
                    } else {
                        depth += 1;
                        if depth > MAX_DEPTH {
                            return None;
                        }
                        objects = (objects << 1) | u64::from(open == b'{');
                        if open == b'{' {
                            self.key()?;
                        }
                        continue;
                    }
                }
                b't' => self.word(b"rue")?,
                b'f' => self.word(b"alse")?,
                b'n' => self.word(b"ull")?,
                first => self.number(first)?,
            }
            loop {
                if depth == 0 {
                    return Some(());
                }
                let object = objects & 1 == 1;
                match self.next()? {
                    b',' => {
                        if object {
                            self.key()?;
                        }
                        break;
                    }
                    b'}' if object => {}
                    b']' if !object => {}
                    _ => return None,
                }
                depth -= 1;
                objects >>= 1;
            }
        }
    }

    fn word(&mut self, rest: &[u8]) -> Option<()> {
        self.text[self.at..].starts_with(rest).then_some(())?;
        self.at += rest.len();
        Some(())
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while self.text.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self, mut first: u8) -> Option<()> {
        let start = self.at;
        if first == b'-' {
            first = *self.text.get(self.at)?;
            self.at += 1;
        }
        if !first.is_ascii_digit() || self.digits() > 0 && first == b'0' {
            return None;
        }
        if self.text.get(self.at) == Some(&b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return None;
            }
        }
        // An exponent can leave the range of a float, and so can many digits.
        let exponent = matches!(self.text.get(self.at), Some(b'e' | b'E'));
        (!exponent && self.at - start < 100).then_some(())
    }

    /// The rest of a string, after its opening quote.
    fn string(&mut self) -> Option<()> {
        loop {
            self.at += plain(&self.text[self.at..]);
            let byte = *self.text.get(self.at)?;
            self.at += 1;
            match byte {
                b'"' => return Some(()),
                b'\\' => self.escape()?,
                _ => return None,
            }
        }
    }

    fn escape(&mut self) -> Option<()> {
        let byte = *self.text.get(self.at)?;
        self.at += 1;
        match byte {
            b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => Some(()),
            b'u' => {
                let digits = self.text.get(self.at..self.at + 4)?;
                let mut code = 0;
                for &digit in digits {
                    code = code * 16 + char::from(digit).to_digit(16)?;
                }
                self.at += 4;
                (!(0xd800..0xe000).contains(&code)).then_some(())
            }
            _ => None,
        }
    }
}

/// Length of the start of `text` without a quote, a backslash or a control
/// character. Eight bytes are compared at once.
fn plain(text: &[u8]) -> usize {
    const ONES: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    let below = |word: u64, limit: u64| word.wrapping_sub(ONES * limit) & !word & HIGH;
    let equal = |word: u64, byte: u8| below(word ^ (ONES * u64::from(byte)), 1);
    let mut at = 0;
    while let Some(chunk) = text.get(at..at + 8) {
        let word = u64::from_le_bytes(chunk.try_into().expect("eight bytes"));
        let stop = below(word, 0x20) | equal(word, b'"') | equal(word, b'\\');
        if stop != 0 {
            return at + stop.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    let special = |&b: &u8| b < 0x20 || b == b'"' || b == b'\\';
    let rest = &text[at..];
    at + rest.iter().position(special).unwrap_or(rest.len())
}

#[cfg(test)]
mod tests;
