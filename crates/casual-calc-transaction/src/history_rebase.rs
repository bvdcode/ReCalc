//! Stored inverses use the same coordinates as the optimistic workbook.
use std::borrow::Cow;

use casual_calc_model::Workbook;

use crate::{
    History, Operation,
    transform::{SheetNames, Side, TransformError, cell_target, is_noop, transform_with_formulas},
};

/// Ordinary peer writes leave history alone, including writes to the same cell
/// (docs/69). A rename can move a reference even when its cell stays put.
fn moves_targets(op: &Operation) -> bool {
    match op {
        Operation::Batch(ops) => ops.iter().any(moves_targets),
        Operation::InsertRows { .. }
        | Operation::DeleteRows { .. }
        | Operation::InsertColumns { .. }
        | Operation::DeleteColumns { .. }
        | Operation::MoveRows { .. }
        | Operation::MoveColumns { .. }
        | Operation::ShiftCells { .. }
        | Operation::MoveRange { .. }
        | Operation::InsertSheet { .. }
        | Operation::RemoveSheet { .. }
        | Operation::RenameSheet { .. }
        | Operation::MoveSheet { .. } => true,
        _ => false,
    }
}

impl History {
    pub(super) fn rebase(
        &mut self,
        arrival: &Operation,
        sheets: &SheetNames,
        workbook: &mut Workbook,
    ) {
        if let Operation::Batch(members) = arrival {
            let mut names = Cow::Borrowed(sheets);
            for member in members {
                self.rebase(member, &names, workbook);
                crate::sheet_identity::advance_tabs(&mut names, member);
            }
            return;
        }
        let before = self.undo.len();
        for (stack, barrier) in [
            (&mut self.undo, &mut self.undo_barrier),
            (&mut self.redo, &mut self.redo_barrier),
        ] {
            if !moves_targets(arrival)
                && (cell_target(arrival).is_none() || !stack.iter().any(deletes_lines))
            {
                continue;
            }
            if let Err(error) = rebase_stack(stack, arrival, sheets, workbook) {
                *barrier = Some(error);
            }
        }
        if self.undo.len() != before {
            // A mark counts pushes. Removing a target must not pull an older
            // gesture into the next group.
            self.seal();
            self.held_from.set(None);
            self.trim();
        }
    }
}

fn rebase_stack(
    stack: &mut Vec<Operation>,
    arrival: &Operation,
    sheets: &SheetNames,
    workbook: &mut Workbook,
) -> Result<(), TransformError> {
    let mut cursor = HistoryCursor {
        against: Cow::Borrowed(arrival),
        sheets: Cow::Borrowed(sheets),
    };
    for i in (0..stack.len()).rev() {
        match cursor.rebase(&stack[i], i != 0, workbook) {
            Ok(mapped) => stack[i] = mapped,
            Err(error) => {
                // A refusal in history cannot reject an already committed edit.
                // The newer suffix is safe. Never execute the stale prefix.
                stack.drain(..=i);
                stack.retain(|op| !is_noop(op));
                return Err(error);
            }
        }
    }
    stack.retain(|op| !is_noop(op));
    Ok(())
}

/// Both the arriving operation and the tab it addresses must describe the
/// state in which the next inverse was recorded, including inside a group.
struct HistoryCursor<'a> {
    against: Cow<'a, Operation>,
    sheets: Cow<'a, SheetNames>,
}

impl HistoryCursor<'_> {
    fn rebase(
        &mut self,
        step: &Operation,
        more: bool,
        workbook: &mut Workbook,
    ) -> Result<Operation, TransformError> {
        if let Operation::Batch(members) = step {
            let mut members = Cow::Borrowed(members);
            if matches!(self.against.as_ref(), Operation::InsertSheet { .. })
                && members
                    .iter()
                    .any(|op| matches!(op, Operation::InsertSheet { .. }))
            {
                crate::sheet_identity::resolve_pending(
                    &self.against,
                    members.to_mut(),
                    &self.sheets,
                    workbook,
                    false,
                )?;
            }
            let mut mapped = Vec::with_capacity(members.len());
            for (i, member) in members.iter().enumerate() {
                let op = self.rebase(member, more || i + 1 < members.len(), workbook)?;
                if !is_noop(&op) {
                    mapped.push(op);
                }
            }
            return Ok(Operation::Batch(mapped));
        }
        if let Some((mapped, earlier)) = preserve_lines(step, &self.against) {
            self.against = Cow::Owned(earlier);
            return Ok(mapped);
        }
        if !moves_targets(&self.against) && !moves_targets(step) {
            return Ok(step.clone());
        }
        let mut mapped =
            transform_with_formulas(step, &self.against, Side::Later, &self.sheets, workbook)?;
        if let Operation::RenameSheet { name, .. } = &mut mapped
            && let Operation::InsertSheet { sheet, .. } = self.against.as_ref()
            && name.eq_ignore_ascii_case(&sheet.name)
        {
            *name = crate::sheet_identity::concurrent_name(
                name,
                self.sheets.iter().map(|(n, _)| n.as_str()),
            );
        }
        if more && moves_targets(step) {
            self.against = Cow::Owned(transform_with_formulas(
                &self.against,
                step,
                Side::Earlier,
                &self.sheets,
                workbook,
            )?);
            crate::sheet_identity::advance_tabs(&mut self.sheets, step);
        }
        Ok(mapped)
    }
}

fn deletes_lines(op: &Operation) -> bool {
    match op {
        Operation::Batch(ops) => ops.iter().any(deletes_lines),
        Operation::DeleteRows { .. } | Operation::DeleteColumns { .. } => true,
        _ => false,
    }
}

// A historical deletion reverses a particular insertion. A peer can have
// inserted lines in the middle or started using one of those lines. Keep
// those lines and carry their position back into the older history.
fn preserve_lines(step: &Operation, peer: &Operation) -> Option<(Operation, Operation)> {
    use Operation::{DeleteColumns, DeleteRows, InsertColumns, InsertRows};
    let (sheet, at, count, rows) = match *step {
        DeleteRows { sheet, at, count } => (sheet, at, count, true),
        DeleteColumns { sheet, at, count } => (sheet, at, count, false),
        _ => return None,
    };
    let end = at.checked_add(count)?;
    let (start, kept, after) = match *peer {
        InsertRows {
            sheet: s,
            at: pos,
            count: n,
        } if rows && s == sheet && at < pos && pos < end => (pos, n, end - pos),
        InsertColumns {
            sheet: s,
            at: pos,
            count: n,
        } if !rows && s == sheet && at < pos && pos < end => (pos, n, end - pos),
        _ => {
            let (s, cell) = cell_target(peer)?;
            let pos = if rows { cell.row } else { cell.col };
            if s != sheet || !(at..end).contains(&pos) {
                return None;
            }
            (pos, 1, end - pos - 1)
        }
    };
    let mut parts = Vec::new();
    for (at, count) in [(start + kept, after), (at, start - at)] {
        if count > 0 {
            parts.push(if rows {
                DeleteRows { sheet, at, count }
            } else {
                DeleteColumns { sheet, at, count }
            });
        }
    }
    let earlier = if rows {
        InsertRows {
            sheet,
            at,
            count: kept,
        }
    } else {
        InsertColumns {
            sheet,
            at,
            count: kept,
        }
    };
    Some((Operation::Batch(parts), earlier))
}
