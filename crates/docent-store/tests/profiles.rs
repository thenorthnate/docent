//! Agent profiles (PLAN §4), through the store's public API.

use docent_store::{AgentProfile, EnvVar, NewAgentProfile, Store, StoreError};

fn profile(name: &str, command: &str) -> NewAgentProfile {
    NewAgentProfile {
        name: name.to_string(),
        command: command.to_string(),
        args: vec![],
        env: vec![],
    }
}

fn kiro() -> NewAgentProfile {
    NewAgentProfile {
        // An argument keeps its spaces and quotes, and variables their order.
        args: vec!["acp".into(), "--note=it's \"mine\"".into()],
        env: vec![
            EnvVar {
                name: "KIRO_HOME".into(),
                value: "/Users/mona/kiro=work".into(),
            },
            EnvVar {
                name: "DEBUG".into(),
                value: String::new(),
            },
        ],
        ..profile("Kiro", "kiro-cli")
    }
}

async fn names(store: &Store) -> Vec<String> {
    let profiles = store.agent_profiles().await.expect("lists");
    profiles.into_iter().map(|p| p.profile.name).collect()
}

#[tokio::test]
async fn profiles_survive_reopening_the_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("docent.sqlite");
    let store = Store::open(&path).await.expect("create");
    let id = store.create_agent_profile(&kiro()).await.expect("creates");
    store.close().await;

    let reopened = Store::open(&path).await.expect("reopen");

    assert_eq!(
        reopened.agent_profiles().await.expect("lists"),
        vec![AgentProfile {
            id,
            profile: kiro()
        }]
    );
}

#[tokio::test]
async fn profiles_are_listed_by_name_in_any_case() {
    let store = Store::open_in_memory().await.unwrap();

    for name in ["Kiro", "claude", "Gemini"] {
        store
            .create_agent_profile(&profile(name, "agent"))
            .await
            .unwrap();
    }

    assert_eq!(names(&store).await, ["claude", "Gemini", "Kiro"]);
}

#[tokio::test]
async fn an_edit_replaces_every_field_of_that_profile_only() {
    let store = Store::open_in_memory().await.unwrap();
    let id = store.create_agent_profile(&kiro()).await.unwrap();
    let claude = profile("Claude Code", "claude-agent-acp");
    let other = store.create_agent_profile(&claude).await.unwrap();
    let edited = profile("Kiro at work", "/opt/kiro/kiro-cli");

    store
        .update_agent_profile(id, &edited)
        .await
        .expect("updates");

    assert_eq!(
        store.agent_profiles().await.unwrap(),
        vec![
            AgentProfile {
                id: other,
                profile: claude
            },
            AgentProfile {
                id,
                profile: edited
            },
        ]
    );
}

#[tokio::test]
async fn a_deleted_profile_is_gone_and_cannot_be_edited() {
    let store = Store::open_in_memory().await.unwrap();
    let id = store.create_agent_profile(&kiro()).await.unwrap();

    store.delete_agent_profile(id).await.expect("deletes");
    // Again: a second click does no harm.
    store
        .delete_agent_profile(id)
        .await
        .expect("deletes nothing");

    assert_eq!(names(&store).await, Vec::<String>::new());
    assert_eq!(
        store.update_agent_profile(id, &kiro()).await,
        Err(StoreError::ProfileNotFound(id))
    );
}

#[tokio::test]
async fn two_profiles_cannot_share_a_name() {
    let store = Store::open_in_memory().await.unwrap();
    store.create_agent_profile(&kiro()).await.unwrap();
    let claude = profile("Claude Code", "claude-agent-acp");
    let id = store.create_agent_profile(&claude).await.unwrap();

    let taken = profile("KIRO", "agent");

    let refused = Err(StoreError::ProfileNameTaken("KIRO".into()));
    assert_eq!(store.create_agent_profile(&taken).await, refused);
    assert_eq!(
        store.update_agent_profile(id, &taken).await,
        Err(StoreError::ProfileNameTaken("KIRO".into()))
    );
    assert_eq!(names(&store).await, ["Claude Code", "Kiro"]);
}
