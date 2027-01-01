//! The notifications about the ends of the jobs: a view publishes an event to the event broker, and the pages read it from the
//! API of the broker (`static/js/pt_notify.js`). Another gear can subscribe to the same topic.
//!
//! The broker keeps the events of the last day in a file, so a restart of the server loses nothing.
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use event_broker_sdk::gts::{EventV1, EventV1Traits, TopicV1};
use event_broker_sdk::{Ack, DirectProducer, EventBrokerApi};
use futures_util::StreamExt;
use gts::GtsTypeId;
use toolkit::client_hub::ClientHub;
use toolkit_gts::gts_id;
use toolkit_gts::local::{gts_instance, gts_type_schema};
use toolkit_security::SecurityContext;
use toolkit_security::constants::DEFAULT_SUBJECT_ID;
use uuid::Uuid;

use crate::entity::job;
use crate::web::Cx;

pub const TOPIC: &str = gts_id!("cf.core.events.topic.v1~pt.perftracker.core.jobs.v1");
pub const JOB_ENDED: &str = gts_id!("cf.core.events.event.v1~pt.perftracker.core.job_ended.v0~");
const JOB: &str = gts_id!("pt.perftracker.core.job.v0~");

/// A person can upload a file with the results of the last year
const FRESH: chrono::Duration = chrono::Duration::hours(1);
/// The broker starts together with the server, so the first tries can fail
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_secs(3);
gts_instance! {
    TopicV1 {
        id: gts_id!("cf.core.events.topic.v1~pt.perftracker.core.jobs.v1"),
        description: "What happens to the jobs of PerfTracker".to_owned(),
        retention: None,
    }
}

/// A job has ended. All else is in the API of `PerfTracker`, by the id
#[derive(Debug, Clone)]
#[gts_type_schema(
    dir_path = "schemas",
    base = EventV1,
    type_id = gts_id!("cf.core.events.event.v1~pt.perftracker.core.job_ended.v0~"),
    description = "A job has ended: it is completed, aborted or cancelled.",
    properties = "job_id,project_id,title,suite,status,tests,errors,duration",
    traits = EventV1Traits::builder()
        .with_topic(gts_id!("cf.core.events.topic.v1~pt.perftracker.core.jobs.v1"))
        .with_allowed_subject_types([gts_id!("pt.perftracker.core.job.v0~")])
        .build(),
)]
pub struct JobEndedV0 {
    pub job_id: i32,
    pub project_id: i32,
    pub title: String,
    pub suite: String,
    /// COMPLETED, ABORTED or CANCELLED
    pub status: String,
    pub tests: i32,
    /// The tests that have failed or have errors
    pub errors: i32,
    /// Seconds
    pub duration: i64,
}

impl JobEndedV0 {
    fn new(job: &job::Model) -> Self {
        JobEndedV0 {
            job_id: job.id,
            project_id: job.project_id,
            title: job.title.clone(),
            suite: job.suite_name.clone(),
            status: crate::job::status(job).name,
            tests: job.tests_total,
            errors: job.tests_errors,
            duration: crate::job::duration(job),
        }
    }
}

/// For the list of our types: what a job tells when it ends, the topic, and the types that both are made from. They are of the broker
pub fn documents() -> Vec<serde_json::Value> {
    use gts::GtsSchema;
    let topic = serde_json::json!({
        "id": TOPIC, "title": "Jobs", "description": "What happens to the jobs of PerfTracker. The event broker has this topic",
    });
    vec![JobEndedV0::gts_schema_with_refs_allof(), EventV1::<()>::gts_schema_with_refs_allof(), topic]
}

async fn connect(hub: &ClientHub, tenant: Uuid) -> anyhow::Result<DirectProducer> {
    let ctx = SecurityContext::builder().subject_id(DEFAULT_SUBJECT_ID).subject_tenant_id(tenant).build()?;
    let producer = DirectProducer::builder()
        .broker(hub.get::<dyn EventBrokerApi>()?)
        .security_context(ctx)
        .source("perftracker")
        .client_agent("perftracker")
        .topics([TOPIC])
        .event_type_patterns([JOB_ENDED])
        .build()
        .await?;
    Ok(producer)
}

pub struct Events {
    hub: Arc<ClientHub>,
    /// By the tenant
    producers: tokio::sync::Mutex<HashMap<Uuid, Arc<DirectProducer>>>,
}

impl Events {
    pub fn new(hub: Arc<ClientHub>) -> Self {
        Events { hub, producers: Default::default() }
    }

    /// It connects at the first use: the broker is not ready yet when this gear starts
    async fn producer(&self, tenant: Uuid) -> anyhow::Result<Arc<DirectProducer>> {
        let mut producers = self.producers.lock().await;
        if let Some(producer) = producers.get(&tenant) {
            return Ok(producer.clone());
        }
        let producer = Arc::new(connect(&self.hub, tenant).await?);
        producers.insert(tenant, producer.clone());
        Ok(producer)
    }

    async fn publish(&self, tenant: Uuid, uuid: Uuid, job: JobEndedV0) -> anyhow::Result<()> {
        let event = EventV1::builder(job.clone())
            .id(uuid)
            .subject_tenant(tenant)
            .subject(job.job_id.to_string())
            .subject_type_of(GtsTypeId::new(JOB))
            .build()?;
        self.producer(tenant).await?.publish(event, Ack::Accepted).await?;
        Ok(())
    }
}

/// The broker does not close its streams when the server stops, and the server waits half a minute for them
pub fn end_with(answer: axum::response::Response, stop: impl Future<Output = ()> + Send + 'static) -> axum::response::Response {
    let mut answer = answer.map(|body| axum::body::Body::from_stream(body.into_data_stream().take_until(Box::pin(stop))));
    // nginx must send every event at once
    answer.headers_mut().insert("x-accel-buffering", http::HeaderValue::from_static("no"));
    answer
}

/// The results of the job are here: they can answer requests to run tests again. Call it after the transaction. The client of the job
/// does not get the errors
pub async fn job_has_results(cx: &Cx, id: i32) {
    let close = async {
        let conn = cx.conn()?;
        crate::suites::answer_reruns(&cx.app, cx.q(&conn), id).await
    };
    match close.await {
        Ok(closed) if closed.is_empty() => {}
        Ok(closed) => tracing::info!("the job {id} closes the requests to run tests again: {closed:?}"),
        Err(e) => tracing::warn!("the requests to run tests again are not checked after the job {id}: {e}"),
    }
}

/// Tells everybody that the job has ended. Call it after the transaction. The client of the job does not wait for the broker,
/// and does not get its errors
pub async fn job_ended(cx: &Cx, id: i32) {
    job_has_results(cx, id).await;
    notify(cx, id, false).await;
}

/// The same for a new job that comes as a whole, from a client without heartbeats. Old results are not news
pub async fn job_uploaded(cx: &Cx, id: i32) {
    notify(cx, id, true).await;
}

async fn notify(cx: &Cx, id: i32, only_fresh: bool) {
    let job = async {
        let conn = cx.conn()?;
        cx.q(&conn).get::<job::Entity>(id.into()).await
    };
    let job = match job.await {
        Ok(Some(job)) if only_fresh && job.end.is_none_or(|end| end < crate::py::now() - FRESH) => return,
        Ok(Some(job)) => JobEndedV0::new(&job),
        Ok(None) => return,
        Err(e) => return tracing::warn!("no notification about the end of the job {id}: {e}"),
    };
    let (app, tenant, uuid) = (cx.app.clone(), cx.tenant, Uuid::new_v4());
    tokio::spawn(async move {
        for n in 1.. {
            match app.events.publish(tenant, uuid, job.clone()).await {
                Ok(()) => return,
                Err(e) if n == TRIES => return tracing::warn!("no notification about the end of the job {id}: {e:#}"),
                Err(e) => tracing::debug!("the event broker does not take the end of the job {id} yet: {e:#}"),
            }
            tokio::time::sleep(PAUSE).await;
        }
    });
}
