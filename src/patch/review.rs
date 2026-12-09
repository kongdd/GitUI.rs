use super::Line;

#[derive(Clone, Copy)]
pub struct ReviewChunk {
    old: HunkRange,
    new: HunkRange,
}

#[derive(Clone, Copy)]
struct HunkRange {
    start: usize,
    end: Option<usize>, // Inclusive; an empty range has only an anchor.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewLocation {
    pub old_path: bool,
    pub start: usize,
    pub end: usize,
    pub line: Option<usize>,
    pub editor_line: usize,
}

impl ReviewChunk {
    pub fn parse(header: &str) -> Option<Self> {
        let (old, rest) = header.strip_prefix("@@ -")?.split_once(" +")?;
        let (new, heading) = rest.split_once(" @@")?;
        if !heading.is_empty() && !heading.starts_with(' ') {
            return None;
        }
        Some(Self { old: HunkRange::parse(old)?, new: HunkRange::parse(new)? })
    }

    pub(super) fn starts(self) -> (usize, usize) {
        (self.old.start, self.new.start)
    }

    pub(super) fn removal_anchor(self, next_new: usize) -> usize {
        // At the end of a hunk or in an empty range, use the preceding surviving line.
        next_new.min(self.new.end.unwrap_or(self.new.start)).max(1)
    }

    pub fn location(self, line: &Line<'_>, old_side: bool) -> ReviewLocation {
        let old_path = match (line.old, line.new) {
            (Some(_), Some(_)) => old_side,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => self.old.end.is_some() && (old_side || self.new.end.is_none()),
        };
        let (range, number) = if old_path { (self.old, line.old) } else { (self.new, line.new) };
        let start = range.start.max(1);
        ReviewLocation {
            old_path,
            start,
            end: range.end.unwrap_or(start),
            line: number,
            editor_line: line.new.or(line.removal_anchor).unwrap_or(self.new.start.max(1)),
        }
    }
}

impl HunkRange {
    fn parse(range: &str) -> Option<Self> {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        let start = decimal(start)?;
        let end = match decimal(count)? {
            0 => None,
            count if start > 0 => Some(start.checked_add(count - 1)?),
            _ => return None,
        };
        Some(Self { start, end })
    }
}

fn decimal(text: &str) -> Option<usize> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}
