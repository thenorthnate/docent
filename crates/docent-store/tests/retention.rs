//! How long agent transcripts are kept (PLAN §5.6), through the store's
//! public API.

use docent_store::{Store, StoreError};

#[tokio::test]
async fn transcripts_are_kept_30_days_until_set_and_the_choice_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docent.sqlite");
    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.transcript_days().await, Ok(30));
    for days in [1, 3650, 7] {
        store.set_transcript_days(days).await.expect("sets");
    }
    store.close().await;

    let store = Store::open(&path).await.unwrap();

    assert_eq!(store.transcript_days().await, Ok(7));
}

/// The denial: no days would delete every transcript at the next start.
#[tokio::test]
async fn a_number_of_days_out_of_range_is_refused_and_changes_nothing() {
    let store = Store::open_in_memory().await.unwrap();
    store.set_transcript_days(7).await.unwrap();

    for days in [0, 3651, u32::MAX] {
        let err = store.set_transcript_days(days).await.unwrap_err();
        assert_eq!(err, StoreError::InvalidTranscriptDays);
        assert_eq!(err.kind(), "invalid_transcript_days");
    }

    assert_eq!(store.transcript_days().await, Ok(7));
}

/// The denial: a value Docent didn't write must not decide what is deleted.
#[tokio::test]
async fn a_damaged_setting_is_an_error_not_a_guess() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docent.sqlite");
    let store = Store::open(&path).await.unwrap();
    let options = sqlx::sqlite::SqliteConnectOptions::new().filename(&path);
    let raw = sqlx::SqlitePool::connect_with(options).await.unwrap();
    for value in ["0", "-1", "soon", ""] {
        sqlx::query("INSERT OR REPLACE INTO settings (key, value) VALUES ('transcript_days', ?1)")
            .bind(value)
            .execute(&raw)
            .await
            .unwrap();

        let read = store.transcript_days().await;

        assert!(
            matches!(read, Err(StoreError::Database(_))),
            "{value:?}: {read:?}"
        );
    }
}
