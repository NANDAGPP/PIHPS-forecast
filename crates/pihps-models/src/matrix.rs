//! The table of numbers that models read.

use polars::prelude::DataFrame;

use crate::ModelError;

/// Named feature columns of equal length, without missing values.
#[derive(Debug, Clone, PartialEq)]
pub struct FeatureMatrix {
    names: Vec<String>,
    rows: usize,
    /// Column after column, the layout both model libraries read directly.
    values: Vec<f64>,
}

impl FeatureMatrix {
    pub fn from_frame(frame: &DataFrame, names: Vec<String>) -> Result<Self, ModelError> {
        let mut values = Vec::with_capacity(names.len() * frame.height());
        for name in &names {
            let column = frame.column(name)?.f64()?;
            for value in column.iter() {
                values.push(value.ok_or_else(|| ModelError::Null(name.clone()))?);
            }
        }
        Ok(Self {
            names,
            rows: frame.height(),
            values,
        })
    }

    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// All values, column after column.
    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// The columns in the order of [`names`](Self::names).
    pub fn columns(&self) -> impl Iterator<Item = &[f64]> {
        (0..self.names.len()).map(|i| &self.values[i * self.rows..(i + 1) * self.rows])
    }

    pub fn column(&self, name: &str) -> Option<&[f64]> {
        let index = self.names.iter().position(|n| n == name)?;
        self.columns().nth(index)
    }

    /// A copy of the given rows, in the given order.
    pub fn select(&self, rows: &[usize]) -> Self {
        Self {
            names: self.names.clone(),
            rows: rows.len(),
            values: self
                .columns()
                .flat_map(|column| rows.iter().map(|&row| column[row]))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use polars::prelude::df;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn columns_follow_the_requested_order() {
        let frame = df!("a" => [1.0, 2.0, 3.0], "b" => [4.0, 5.0, 6.0]).unwrap();
        let matrix = FeatureMatrix::from_frame(&frame, names(&["b", "a"])).unwrap();
        assert_eq!(matrix.values(), [4.0, 5.0, 6.0, 1.0, 2.0, 3.0]);
        assert_eq!(matrix.column("a").unwrap(), [1.0, 2.0, 3.0]);
        assert_eq!(matrix.column("c"), None);

        let selected = matrix.select(&[2, 0]);
        assert_eq!(selected.rows(), 2);
        assert_eq!(selected.values(), [6.0, 4.0, 3.0, 1.0]);
    }

    #[test]
    fn nulls_and_unknown_columns_are_errors() {
        let frame = df!("a" => [Some(1.0), None]).unwrap();
        let error = FeatureMatrix::from_frame(&frame, names(&["a"])).unwrap_err();
        assert!(matches!(error, ModelError::Null(name) if name == "a"));
        assert!(FeatureMatrix::from_frame(&frame, names(&["z"])).is_err());
    }
}
