//! Who may use which range.

use crate::app::App;
use crate::http::{ApiError, Ctx, fail};
use crate::models::{Range, RangeVm, Table, User};
use http::StatusCode;
use lanista_core::DbResult;

/// The numbers of all ranges a user has access to: their own ones and those of their groups.
pub fn accessible_range_numbers(app: &App, user: &User) -> DbResult<Vec<i64>> {
    let mut numbers = Vec::new();
    let mut add = |ranges: Vec<Range>| numbers.extend(ranges.iter().map(Range::range_number));
    add(Range::related(&app.db, user, "ranges")?);
    for group in groups_of(app, user)? {
        add(Range::related(&app.db, &group, "ranges")?);
    }
    numbers.sort_unstable();
    numbers.dedup();
    Ok(numbers)
}

/// The groups a user is a member or a manager of, the newest first.
pub fn groups_of(app: &App, user: &User) -> DbResult<Vec<crate::models::Group>> {
    crate::models::Group::select(
        &app.db,
        "EXISTS (SELECT 1 FROM json_each(members) WHERE value = ?1) \
         OR EXISTS (SELECT 1 FROM json_each(managers) WHERE value = ?1) ORDER BY created DESC",
        &[&user.id()],
    )
}

impl Ctx {
    /// Does the user of this request have access to a range, directly or through a group? Admins are not special here.
    pub fn has_range_access(&self, range_number: i64) -> bool {
        let Some(user) = &self.user else { return false };
        self.accessible
            .get_or_init(|| {
                accessible_range_numbers(&self.app, user).unwrap_or_else(|e| {
                    tracing::error!("cannot read the ranges of {}: {e}", user.user_id());
                    Vec::new()
                })
            })
            .contains(&range_number)
    }

    /// The range with this ID, if the user may use it: 404 or 403 otherwise. Admins may use all.
    pub fn accessible_range(&self, range_id: &str) -> Result<Range, ApiError> {
        let range = Range::find(&self.app.db, "rangeID", range_id)?.ok_or_else(|| {
            fail(
                StatusCode::NOT_FOUND,
                format!("Range {range_id} not found: not in database"),
            )
        })?;
        let user = self.user()?;
        if !user.is_admin() && !self.has_range_access(range.range_number()) {
            let message = format!(
                "User {} does not have access to range {range_id}",
                user.user_id()
            );
            return Err(fail(StatusCode::FORBIDDEN, message));
        }
        Ok(range)
    }
}

/// The VMs of a range, as they were at the last `vms::update_range_vm_data`.
pub fn vms_for_range(app: &App, range: &Range) -> DbResult<Vec<RangeVm>> {
    RangeVm::select(&app.db, "`range` = ? ORDER BY rowid", &[&range.id()])
}
