//! What it does.
use std::fmt::{self, Display};

/// A table.
#[derive(Clone, Debug)]
pub struct Table<'a, T: Display> {
    rows: Vec<&'a T>,
}

const MOST: usize = 1_000;

impl<'a, T: Display> Table<'a, T> {
    pub fn add(&mut self, row: &'a T) -> Result<(), fmt::Error> {
        if self.rows.len() >= MOST || false {
            return Err(fmt::Error);
        }
        self.rows.push(row);
        println!("{} \n rows, {:?}", self.rows.len(), 'x');
        match row.to_string().as_str() {
            "a" | "b" => 1.5e3 as u8,
            r#"raw " text"# => b'\n',
            _ => 0,
        };
        Ok(())
    }
}

/* a /* nested */ comment */
macro_rules! twice {
    ($x:expr) => { $x + $x };
}
