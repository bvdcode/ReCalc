//! Stable identities for created sheets and ordered insertions.
use std::{borrow::Cow, collections::BTreeSet};

use crate::{Operation, transform::SheetNames};

use casual_calc_model::Workbook;

/// Pick the first available default name starting after the current tab count.
#[must_use]
pub fn new_sheet_name(workbook: &Workbook) -> String {
    let used: BTreeSet<_> = workbook
        .sheets
        .iter()
        .map(|sheet| sheet.name.to_ascii_lowercase())
        .collect();
    let mut next = workbook.sheets.len() + 1;
    while used.contains(&format!("sheet{next}")) {
        next += 1;
    }
    format!("Sheet{next}")
}

/// Pick the first free copy suffix that fits an Excel tab name.
#[must_use]
pub fn sheet_copy_name(workbook: &Workbook, base: &str) -> String {
    with_suffix(base, workbook.sheets.iter().map(|s| s.name.as_str()), |n| {
        format!(" ({n})")
    })
}

/// A pending copy already owns "Name (2)" on its author, but the server
/// hasn't seen it. Use a separate sequence for concurrent insertions. When a
/// third author meets both earlier inserts, continue the same sequence.
pub(super) fn concurrent_name<'a>(base: &str, names: impl Iterator<Item = &'a str>) -> String {
    let stem = match base.rsplit_once('-') {
        Some((stem, n)) if n.parse::<u32>().is_ok() => stem,
        _ => base,
    };
    with_suffix(stem, names, |n| format!("-{n}"))
}

fn with_suffix<'a>(
    base: &str,
    names: impl Iterator<Item = &'a str>,
    suffix: impl Fn(u64) -> String,
) -> String {
    const TAB_LIMIT: usize = 31;
    let used: BTreeSet<_> = names.map(str::to_ascii_lowercase).collect();
    for n in 2u64.. {
        let suffix = suffix(n);
        let mut room = TAB_LIMIT - suffix.len();
        let stem: String = base
            .chars()
            .take_while(|c| {
                if c.len_utf16() > room {
                    return false;
                }
                room -= c.len_utf16();
                true
            })
            .collect();
        let name = if stem.len() < base.len() {
            format!("{}{suffix}", stem.trim_end_matches([' ', '(']))
        } else {
            stem + &suffix
        };
        if !used.contains(&name.to_ascii_lowercase()) {
            return name;
        }
    }
    unreachable!("a finite sheet list cannot occupy every suffix")
}

/// Sheet indices for each member refer to the state left by its predecessors.
pub(super) fn advance_tabs(names: &mut Cow<'_, SheetNames>, op: &Operation) {
    match op {
        Operation::InsertSheet { index, sheet } => {
            let at = (*index).min(names.len());
            names.to_mut().insert(at, (sheet.name.clone(), sheet.id));
        }
        Operation::RemoveSheet { index } if *index < names.len() => {
            names.to_mut().remove(*index);
        }
        Operation::MoveSheet { from, to } if *from < names.len() && *to < names.len() => {
            let tab = names.to_mut().remove(*from);
            names.to_mut().insert(*to, tab);
        }
        Operation::RenameSheet { index, name } if *index < names.len() => {
            names.to_mut()[*index].0.clone_from(name);
        }
        Operation::Batch(members) => {
            for member in members {
                advance_tabs(names, member);
            }
        }
        _ => {}
    }
}

pub(super) struct PendingRename {
    pub references: Vec<Operation>,
    pub rename: Operation,
}

/// Resolve a conflicting name before the ordinary index transform. The
/// pending operations refer to the author's tab up to its rename or removal.
/// Only these formulas follow it. References in the shared base still bind
/// to the first committed tab.
pub(super) fn resolve_pending(
    earlier: &Operation,
    pending: &mut [Operation],
    names: &SheetNames,
    workbook: &mut Workbook,
    optimistic: bool,
) -> Result<Option<PendingRename>, crate::transform::TransformError> {
    use crate::transform::{
        Side, carries_a_reference, map_sheet_index, rename_carried, transform_with_formulas,
    };
    let Operation::InsertSheet { sheet: peer, .. } = earlier else {
        return Ok(None);
    };
    let reserved: Vec<_> = pending
        .iter()
        .filter_map(|op| match op {
            Operation::InsertSheet { sheet, .. } => Some(sheet.name.clone()),
            _ => None,
        })
        .collect();
    let mut active: Option<(usize, String)> = None;
    let mut corrections = Vec::new();
    for op in pending {
        if let Some((index, ref name)) = active {
            if matches!(op, Operation::RenameSheet { index: i, .. } if *i == index)
                || map_sheet_index(index, op).is_none()
            {
                active = None;
                corrections.clear();
                continue;
            }
            for correction in &mut corrections {
                *correction =
                    transform_with_formulas(correction, op, Side::Earlier, names, workbook)?;
            }
            if carries_a_reference(op) {
                let renamed = rename_carried(op, &peer.name, name, workbook)?;
                if optimistic && renamed != *op {
                    corrections.push(renamed.clone());
                }
                *op = renamed;
            }
            active = map_sheet_index(index, op).map(|i| (i, name.clone()));
        }
        if let Operation::InsertSheet { index, sheet } = op
            && sheet.name.eq_ignore_ascii_case(&peer.name)
            && sheet.id != peer.id
        {
            sheet.name = concurrent_name(
                &sheet.name,
                names
                    .iter()
                    .map(|(n, _)| n.as_str())
                    .chain(reserved.iter().map(String::as_str)),
            );
            active = Some((*index, sheet.name.clone()));
        }
    }
    Ok(active.map(|(index, name)| PendingRename {
        references: corrections,
        rename: Operation::RenameSheet { index, name },
    }))
}
