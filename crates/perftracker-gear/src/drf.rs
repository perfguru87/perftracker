//! The validation of the fields like in the serializers of DRF, with the same texts of the errors
use std::sync::LazyLock;

use regex::Regex;

use crate::dbtypes::Uuid;
use crate::py::{self, Dict, J};

pub struct Validator<'a> {
    pub data: &'a Dict,
    errors: Vec<String>,
}

/// An error, or no value because the field is absent
type Checked<T> = Option<Option<T>>;

impl<'a> Validator<'a> {
    pub fn new(data: &'a Dict) -> Self {
        Validator { data, errors: vec![] }
    }

    pub fn error(&mut self, field: &str, text: &str, code: &str) {
        self.errors.push(format!("{}: [ErrorDetail(string={}, code='{code}')]", py::str_repr(field), py::str_repr(text)));
    }

    /// `{'name': [ErrorDetail(string='...', code='...')]}`
    pub fn finish(self) -> Result<(), String> {
        if self.errors.is_empty() { Ok(()) } else { Err(format!("{{{}}}", self.errors.join(", "))) }
    }

    fn value(&mut self, field: &str, required: bool, null: bool) -> Checked<&'a J> {
        match self.data.get(field) {
            None if required => self.error(field, "This field is required.", "required"),
            None => return Some(None),
            Some(J::Null) if null => return Some(None),
            Some(J::Null) => self.error(field, "This field may not be null.", "null"),
            Some(v) => return Some(Some(v)),
        }
        None
    }

    fn text(&mut self, field: &str, max: usize, required: bool, null: bool) -> Option<String> {
        let text = match self.value(field, required, null)?? {
            J::Str(s) => s.trim().to_owned(),
            v @ (J::Int(_) | J::Float(_)) => v.to_text(),
            _ => {
                self.error(field, "Not a valid string.", "invalid");
                return None;
            }
        };
        if text.is_empty() && required {
            self.error(field, "This field may not be blank.", "blank");
        } else if py::len(&text) > max {
            self.error(field, &format!("Ensure this field has no more than {max} characters."), "max_length");
        } else if text.contains('\0') {
            self.error(field, "Null characters are not allowed.", "null_characters_not_allowed");
        } else if !py::is_storable(&text) {
            self.error(field, "Surrogate characters are not allowed: U+D800.", "surrogate_characters_not_allowed");
        } else {
            return Some(text);
        }
        None
    }

    pub fn required(&mut self, field: &str, max: usize) -> String {
        self.text(field, max, true, false).unwrap_or_default()
    }
    /// Can be empty, but not null. None: it is absent
    pub fn optional(&mut self, field: &str, max: usize) -> Option<String> {
        self.text(field, max, false, false)
    }
    pub fn nullable(&mut self, field: &str, max: usize) -> Option<String> {
        self.text(field, max, false, true)
    }

    pub fn int(&mut self, field: &str) -> Option<i32> {
        static ZEROS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.0*\s*$").expect("regex"));
        let text = match self.value(field, false, true)?? {
            v @ (J::Str(_) | J::Int(_) | J::Float(_)) => v.to_text(),
            _ => String::new(),
        };
        let Some(value) = py::parse_int(&ZEROS.replace(&text, "")) else {
            self.error(field, "A valid integer is required.", "invalid");
            return None;
        };
        if value > i32::MAX.into() {
            self.error(field, "Ensure this value is less than or equal to 2147483647.", "max_value");
        } else if value < i32::MIN.into() {
            self.error(field, "Ensure this value is greater than or equal to -2147483648.", "min_value");
        }
        i32::try_from(value).ok()
    }

    pub fn float(&mut self, field: &str) -> Option<f64> {
        let value = match self.value(field, false, true)?? {
            J::Str(s) => py::parse_float(s),
            v @ (J::Int(_) | J::Float(_) | J::Bool(_)) => Some(py::number(v)),
            _ => None,
        };
        if value.is_none() {
            self.error(field, "A valid number is required.", "invalid");
        }
        value
    }

    pub fn uuid(&mut self, field: &str) -> Option<Uuid> {
        let ret = self.value(field, true, false)??.as_str().and_then(Uuid::try_parse);
        if ret.is_none() {
            self.error(field, "Must be a valid UUID.", "invalid");
        }
        ret
    }
}
