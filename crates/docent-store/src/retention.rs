//! How many days agent transcripts are kept (PLAN §5.6). The transcripts
//! themselves are files, not rows.

use std::ops::RangeInclusive;

use crate::{Store, StoreError};

/// How long transcripts are kept until the user chooses.
const DEFAULT_TRANSCRIPT_DAYS: u32 = 30;

/// Zero would delete every transcript at the next start.
pub(crate) const TRANSCRIPT_DAYS: RangeInclusive<u32> = 1..=3650;

impl Store {
    /// How many days agent transcripts are kept.
    pub async fn transcript_days(&self) -> Result<u32, StoreError> {
        let value: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'transcript_days'")
                .fetch_optional(&self.pool)
                .await?;
        let Some(value) = value else {
            return Ok(DEFAULT_TRANSCRIPT_DAYS);
        };
        let days = value.parse().ok();
        days.filter(|days| TRANSCRIPT_DAYS.contains(days))
            .ok_or_else(|| {
                StoreError::Database(format!(
                    "the days to keep transcripts can't be used: {value}"
                ))
            })
    }

    pub async fn set_transcript_days(&self, days: u32) -> Result<(), StoreError> {
        if !TRANSCRIPT_DAYS.contains(&days) {
            return Err(StoreError::InvalidTranscriptDays);
        }
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('transcript_days', ?1) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(days.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
