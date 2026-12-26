//! The output of the launcher of a job: what it has printed to its stdout and stderr, in the order of the prints.
//!
//! A running client sends it in chunks together with its heartbeats, so the page of a job shows it while the job runs.
//! A chunk is a piece of one stream. The chunks of a job have numbers from 0 without gaps.
use sea_orm::{ColumnTrait, Condition, Order, QueryOrder, QuerySelect};
use toolkit_db::secure::DBRunner;

use crate::db::{Q, Set, all_of, int4};
use crate::dbtypes::Uuid;
use crate::entity::job_output::{ActiveModel, Column, Entity, Model};
use crate::error::{Res, suspicious};
use crate::py::{self, Dict, J, Parsed, Time};
use crate::{job, obj};

pub const STREAMS: [&str; 2] = ["stdout", "stderr"];
const MAX_CHUNK_CHARS: usize = 1024 * 1024;
const MAX_CHUNKS_PER_REQUEST: usize = 1000;
const MAX_CHUNKS_PER_READ: i64 = 5000;

pub struct Chunks {
    first: i64,
    rows: Vec<(String, Time, String)>,
}

/// `{"first": 5, "chunks": [{"stream": "stdout", "time": "...", "text": "..."}]}`, `first` is the number of the first chunk
pub fn parse(data: &Dict) -> Res<Chunks> {
    let first = data.get("first").and_then(J::as_int).filter(|n| *n >= 0);
    let Some(first) = first else { return suspicious("'first' must be a non-negative number") };
    let chunks = data.get("chunks").and_then(J::as_list).filter(|l| l.len() <= MAX_CHUNKS_PER_REQUEST);
    let Some(chunks) = chunks else { return suspicious(format!("'chunks' must be a list of up to {MAX_CHUNKS_PER_REQUEST} objects")) };
    let now = py::now();
    let mut rows = vec![];
    for chunk in chunks {
        let (Some(stream), Some(text)) = (chunk.get("stream").as_str().filter(|s| STREAMS.contains(s)), chunk.get("text").as_str()) else {
            return suspicious(format!("a chunk must have 'stream' ({}) and 'text'", STREAMS.join(" or ")));
        };
        let time = match chunk.get("time").as_str().map(py::parse_datetime) {
            None | Some(Ok(None | Some(Parsed::Naive(_)))) => now,
            Some(Ok(Some(Parsed::Aware(t)))) => t.into(),
            Some(Err(e)) => return suspicious(e),
        };
        rows.push((stream.to_owned(), time, py::cut(&py::storable(text), MAX_CHUNK_CHARS).to_owned()));
    }
    // The numbers are in an int column
    Ok(Chunks { first: i64::try_from(first).unwrap_or(i64::MAX / 2), rows })
}

async fn last<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<Option<(i64, i64)>> {
    let row: Vec<(i32, i64)> = q
        .columns::<Entity, _>(all_of().add(Column::JobId.eq(job)), |s| {
            s.columns([Column::Seq, Column::End]).order_by(Column::Seq, Order::Desc).limit(1)
        })
        .await?;
    Ok(row.first().map(|(seq, end)| (i64::from(*seq), *end)))
}

/// The characters in the whole output
pub async fn size<R: DBRunner>(q: Q<'_, R>, job: i32) -> Res<u64> {
    Ok(last(q, job).await?.map_or(0, |(_, end)| u64::try_from(end).unwrap_or(0)))
}

/// Replaces the output of a job with the one from another server: `[number, stream, time, text]` in each line
pub async fn replace<R: DBRunner>(q: Q<'_, R>, job: i32, lines: &[u8], max_chars: i64) -> Res<()> {
    q.delete::<Entity>(all_of().add(Column::JobId.eq(job))).await?;
    let (mut end, mut rows) = (0, vec![]);
    for line in lines.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let line = py::loads(line)?;
        let chunk = line.as_list().unwrap_or_default();
        let text_of = |n: usize| chunk.get(n).and_then(J::as_str);
        let (Some(stream), Some(text)) = (text_of(1).filter(|s| STREAMS.contains(s)), text_of(3)) else {
            return suspicious("the output of the job has a wrong line");
        };
        let time = match text_of(2).map(py::parse_datetime) {
            Some(Ok(Some(Parsed::Aware(t)))) => t.into(),
            _ => py::now(),
        };
        if end >= max_chars {
            break;
        }
        let text = py::cut(&py::storable(text), MAX_CHUNK_CHARS).to_owned();
        end += py::len(&text) as i64;
        let seq = crate::test::int32(rows.len() as i64)?;
        rows.push(ActiveModel {
            job_id: Set(job),
            seq: Set(seq),
            stream: Set(stream.to_owned()),
            time: Set(time),
            text: Set(text),
            end: Set(end),
            ..Default::default()
        });
    }
    let mut rows = rows.into_iter();
    loop {
        let part: Vec<_> = rows.by_ref().take(MAX_CHUNKS_PER_REQUEST).collect();
        if part.is_empty() {
            return Ok(());
        }
        q.insert_many::<Entity>(part).await?;
    }
}

/// Adds the chunks to the output of a job. The chunks that the job already has are skipped, so a client can repeat
/// a request that got no answer.
///
/// Returns {"next": the number of the next chunk to send, "full": true if the output has reached its limit}, or None if
/// there is no such job
pub async fn append<R: DBRunner>(q: Q<'_, R>, uuid: Uuid, chunks: Chunks, max_chars: i64) -> Res<Option<J>> {
    let Chunks { first, rows } = chunks;
    let count = rows.len() as i64;
    // Two requests of one job must not add the same numbers
    q.lock_job_uuid(uuid, true).await?;
    let Some(job) = job::by_uuid(q, uuid).await? else { return Ok(None) };
    let (mut seq, mut end) = last(q, job.id).await?.map_or((0, 0), |(seq, end)| (seq + 1, end));
    // The server can lose a part, e.g. the job was deleted and created again. The client goes on from here
    seq = seq.max(first);
    let mut new = vec![];
    for (stream, time, text) in rows.into_iter().skip((seq - first) as usize) {
        if end >= max_chars {
            break;
        }
        end += py::len(&text) as i64;
        new.push(ActiveModel {
            job_id: Set(job.id),
            seq: Set(crate::test::int32(seq)?),
            stream: Set(stream),
            time: Set(time),
            text: Set(text),
            end: Set(end),
            ..Default::default()
        });
        seq += 1;
    }
    if !new.is_empty() {
        q.insert_many::<Entity>(new).await?;
    }
    // The client must not send the dropped chunks again and again
    Ok(Some(obj! {"next" => seq.max(first + count), "full" => end >= max_chars}))
}

/// The chunks of a job with the numbers above `after`, or its last `tail` chunks.
///
/// Returns {"chunks": [[seq, stream, time, text]], "next": pass it as `after` to get what comes later,
///          "more": true if this answer does not reach the end, "skipped": true if the answer starts after a gap,
///          "size": characters in the whole output, "full": true if the output has reached its limit}
pub async fn read<R: DBRunner>(q: Q<'_, R>, job: i32, mut after: i64, tail: i64, max_chars: i64) -> Res<J> {
    let Some((last, size)) = last(q, job).await? else {
        return Ok(obj! {"chunks" => J::List(vec![]), "next" => -1, "more" => false, "skipped" => false, "size" => 0, "full" => false});
    };
    let mut skipped = false;
    if tail > 0 {
        after = after.max(last - tail.min(MAX_CHUNKS_PER_READ));
        skipped = after >= 0;
    }
    let cond = all_of().add(Column::JobId.eq(job)).add(Column::Seq.gt(int4(after)));
    let found: Vec<Model> = q.find::<Entity>(cond).order_by(Column::Seq, Order::Asc).limit(MAX_CHUNKS_PER_READ as u64).all(q.run).await?;
    let next = found.last().map_or(after.max(-1), |c| c.seq.into());
    let more = !found.is_empty() && next < last;
    let chunks = found.into_iter().map(|c| J::List(vec![c.seq.into(), c.stream.into(), py::time_iso(&c.time, 'T').into(), c.text.into()]));
    Ok(obj! {
        "chunks" => J::List(chunks.collect()), "next" => next, "more" => more, "skipped" => skipped, "size" => size,
        "full" => size >= max_chars,
    })
}

/// A part of the output for a download: the texts after the chunk `after`, and the number of the last one
pub async fn texts<R: DBRunner>(q: Q<'_, R>, job: i32, stream: Option<&str>, after: i32) -> Res<Option<(String, i32)>> {
    let mut cond = Condition::all().add(Column::JobId.eq(job)).add(Column::Seq.gt(after));
    if let Some(stream) = stream {
        cond = cond.add(Column::Stream.eq(stream));
    }
    let found = q.find::<Entity>(cond).order_by(Column::Seq, Order::Asc).limit(100).all(q.run).await?;
    Ok(found.last().map(|c| c.seq).map(|last| (found.iter().map(|c| c.text.as_str()).collect(), last)))
}
