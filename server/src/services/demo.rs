//! Demo mode (`KUBUNO_DEMO_MODE=1`, set by the core on a public demo instance).
//!
//! The forum module never contacts a third party (feeds are served, never
//! fetched), so nothing has to be refused. What the demo adds is a few
//! fictional topics in the first forum, created the first time somebody opens
//! the forum, so the module is not empty. The visitor who triggers the seeding
//! is the author of the sample posts. Content only uses reserved example
//! domains.

use axum::{
    extract::{Request, State},
    http::Method,
    middleware::Next,
    response::Response,
};
use kubuno_db::params;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::{
    middleware::ForumUser,
    models::{post::CreatePostDto, topic::CreateTopicDto},
    services::{post_service::PostService, topic_service::TopicService},
    state::AppState,
};

/// `(title, opening message, replies)` of every sample topic.
pub const DEMO_TOPICS: &[(&str, &str, &[&str])] = &[
    (
        "Welcome to the demo forum",
        "Hello everyone! This forum is **fictional**: everything here is sample content you can read, reply to or delete.",
        &["Thanks, glad to be here.", "Tip: use the *New topic* button to start your own discussion."],
    ),
    (
        "How do you organise your week?",
        "I block two mornings for focused work and keep the afternoons for meetings. Details in our handbook at https://www.example.org/handbook.",
        &["Same here, with a short stand-up on Monday.", "I plan on Friday evening for the following week."],
    ),
    (
        "Feature ideas for the next release",
        "Share what you would like to see next. Write to ideas@example.com or simply reply below.",
        &["A dark theme for the editor, please."],
    ),
];

/// Serialises the check-then-insert so concurrent first visits seed once.
static SEED_LOCK: Mutex<()> = Mutex::const_new(());

/// Layer seeding the sample topics when the category list is first requested.
/// A no-op unless the demo flag is set; a failure is logged and never blocks
/// the request.
pub async fn demo_seed(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if state.settings.demo_mode && req.method() == Method::GET && req.uri().path() == "/categories" {
        if let Some(user) = req.extensions().get::<ForumUser>().cloned() {
            if let Err(e) = ensure_demo_topics(&state, user.id).await {
                tracing::error!(error = %e, "Demo topics could not be prepared");
            }
        }
    }
    next.run(req).await
}

/// Creates the sample topics when the forum has none. Idempotent.
pub async fn ensure_demo_topics(state: &AppState, author: Uuid) -> Result<(), crate::errors::ForumError> {
    let _guard = SEED_LOCK.lock().await;
    let any: Option<i64> = state
        .db
        .fetch_optional_scalar("SELECT 1 FROM forum.topics LIMIT 1", params![])
        .await?;
    if any.is_some() {
        return Ok(());
    }
    let forum: Option<Uuid> = state
        .db
        .fetch_optional_scalar("SELECT id FROM forum.forums ORDER BY position LIMIT 1", params![])
        .await?;
    let Some(forum_id) = forum else { return Ok(()) };

    for (title, body, replies) in DEMO_TOPICS {
        let dto = CreateTopicDto {
            title: (*title).to_string(),
            body_md: (*body).to_string(),
            topic_type: None,
            is_question: false,
            prefix: None,
            tag_ids: Vec::new(),
            poll: None,
        };
        let (topic, _first) = match TopicService::create(forum_id, author, "normal", dto, true, &state.db).await {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(error = %e, topic = %title, "Demo topic could not be created");
                continue;
            }
        };
        for reply in *replies {
            let dto = CreatePostDto {
                body_md: (*reply).to_string(),
                reply_to_post_id: None,
                mention_user_ids: Vec::new(),
            };
            if let Err(e) = PostService::create(topic.id, forum_id, author, dto, true, &state.db).await {
                tracing::error!(error = %e, topic = %title, "Demo reply could not be created");
            }
        }
    }
    tracing::info!("Demo forum topics created");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_content_is_fictional() {
        for (_, body, replies) in DEMO_TOPICS {
            for text in std::iter::once(body).chain(replies.iter()) {
                for token in text.split_whitespace().filter(|t| t.contains("://") || t.contains('@')) {
                    assert!(token.contains("example."), "non-example address: {token}");
                }
            }
        }
    }

    #[test]
    fn titles_fit_the_validation_limit() {
        for (title, body, _) in DEMO_TOPICS {
            assert!(!title.is_empty() && title.len() <= 500);
            assert!(!body.is_empty());
        }
    }
}
