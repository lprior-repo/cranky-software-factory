pub type Row = Vec<i128>;

pub const MAX_LINE: usize = 4096;
pub const MAX_FIELDS: usize = 64;

#[must_use]
pub fn parse(line: &str) -> Option<Row> {
    if line.len() > MAX_LINE {
        return None;
    }
    let row = line
        .split_ascii_whitespace()
        .take(MAX_FIELDS + 1)
        .map(|field| field.parse::<i128>().ok())
        .collect::<Option<Row>>()?;
    (row.len() <= MAX_FIELDS).then_some(row)
}

#[must_use]
pub fn print(row: &[i128]) -> String {
    row.iter()
        .map(i128::to_string)
        .collect::<Vec<_>>()
        .join(" ")
}
