//! What the test suites send: the results of a job, and forms with files
use std::collections::HashMap;

use bytes::Bytes;
use http::header;
use toolkit_db::secure::DBRunner;

use crate::db::Q;
use crate::dbtypes::Uuid;
use crate::entity::job as entity;
use crate::error::{Error, Res, suspicious};
use crate::events;
use crate::job;
use crate::limits::heavy;
use crate::py::{self, Dict, J};
use crate::tx;
use crate::web::{Cx, Req, Resp};

/// `DATA_UPLOAD_MAX_NUMBER_FIELDS` and `DATA_UPLOAD_MAX_NUMBER_FILES` of Django
const MAX_FIELDS: usize = 1000;
const MAX_FILES: usize = 100;

/// Writes the results. The usual mistakes are already explained, the others are explained here
pub async fn update_job<R: DBRunner>(q: Q<'_, R>, model: entity::Model, data: &Dict) -> Res<i32> {
    let uuid = model.uuid;
    job::update(q, model, data).await.map_err(|e| match e {
        Error::Value(e) => {
            tracing::warn!("can't save job {uuid}: {e}");
            Error::Suspicious(format!("wrong value in the job json: {e}"))
        }
        e => e,
    })
}

/// The text of an error that the request has caused. The other errors go on
pub fn explain(e: Error) -> Res<String> {
    match e {
        Error::Suspicious(e) | Error::Value(e) | Error::Data(e) => Ok(e),
        Error::Validation(e) => Ok(format!("[{}]", py::str_repr(&e))),
        e => Err(e),
    }
}

/// (the status, the text for a person)
pub async fn job(cx: &Cx, body: &[u8], title: &str, project: Option<&str>) -> Res<(u16, String)> {
    let mut data = match heavy(|| py::loads(body)) {
        Ok(J::Dict(d)) => d,
        Ok(_) => return Ok((400, "a json object is expected".into())),
        Err(e) => return Ok((415, format!("can't load json: {e}"))),
    };
    if !title.is_empty() {
        data.set("job_title", title);
    }
    if let Some(project) = project {
        data.set("project_name", project);
    }
    let Some(uuid) = data.get("uuid").filter(|u| u.is_true()).map(|u| u.to_text().to_lowercase()) else {
        return Ok((400, "job 'uuid' is no set".into()));
    };
    let Some(uuid) = py::valid_uuid(&uuid) else { return Ok((400, format!("job 'uuid' value '{uuid}' is not valid"))) };
    let append = data.get("append").is_some_and(J::is_true);

    // A failed upload must not leave a part of its changes
    let saved: Res<(i32, bool)> = tx!(cx, |q| {
        // A heartbeat can create the same job at the same time
        q.lock_job_uuid(uuid, true).await?;
        let old = job::by_uuid(q, uuid).await?;
        let is_new = old.is_none();
        let id = update_job(q, old.unwrap_or_else(|| job::new(uuid)), &data).await?;
        Ok((id, is_new))
    });
    if let Ok((id, is_new)) = saved {
        // A client can add results after the end of its job
        events::job_has_results(cx, id).await;
        if is_new {
            events::job_uploaded(cx, id).await;
        }
    }
    match saved {
        Ok((id, is_new)) => Ok((
            200,
            format!(
                "OK, job {id} has been {}",
                if is_new {
                    "created"
                } else if append {
                    "appended"
                } else {
                    "updated"
                }
            ),
        )),
        Err(e) => Ok((400, explain(e)?)),
    }
}

pub fn text_answer((status, text): (u16, String)) -> Resp {
    Resp::text(status, text)
}

pub struct File {
    pub name: String,
    pub data: Bytes,
}

/// The fields and the files of a form
#[derive(Default)]
pub struct Form {
    pub fields: Dict,
    /// Where the names are in `fields`
    index: HashMap<String, usize>,
    /// All values in their order: a list with several selected items sends its name several times
    pub all: Vec<(String, String)>,
    pub files: Vec<(String, File)>,
}

impl Form {
    pub fn file(&mut self, name: &str) -> Option<File> {
        let n = self.files.iter().rposition(|(n, _)| n == name)?;
        Some(self.files.swap_remove(n).1)
    }

    fn set(&mut self, name: &str, value: &str) -> Res<()> {
        if self.all.len() >= MAX_FIELDS {
            return suspicious(format!("the form has more than {MAX_FIELDS} fields"));
        }
        match self.index.get(name) {
            Some(n) => self.fields.0[*n].1 = value.into(),
            None => {
                self.index.insert(name.into(), self.fields.0.len());
                self.fields.0.push((name.into(), value.into()));
            }
        }
        self.all.push((name.into(), value.into()));
        Ok(())
    }

    /// The last value, or an empty text
    pub fn text(&self, name: &str) -> &str {
        self.fields.get(name).and_then(J::as_str).unwrap_or("")
    }

    pub fn has(&self, name: &str) -> bool {
        self.fields.has(name)
    }

    pub fn list(&self, name: &str) -> Vec<String> {
        self.all.iter().filter(|(n, _)| n == name).map(|(_, v)| v.clone()).collect()
    }

    pub async fn read(req: &Req) -> Res<Form> {
        let mut ret = Form::default();
        match req.content_type().as_str() {
            "application/x-www-form-urlencoded" => {
                for (k, v) in form_urlencoded::parse(&req.body) {
                    ret.set(&k, &v)?;
                }
            }
            "multipart/form-data" => {
                let wrong = |e: multer::Error| Error::Suspicious(format!("can't read the form: {e}"));
                let boundary = multer::parse_boundary(req.header(header::CONTENT_TYPE)).map_err(wrong)?;
                let body = req.body.clone();
                let stream = futures_util::stream::once(async move { Ok::<_, std::io::Error>(body) });
                let mut form = multer::Multipart::new(stream, boundary);
                let mut files = 0;
                while let Some(field) = form.next_field().await.map_err(wrong)? {
                    files += usize::from(field.file_name().is_some());
                    if files > MAX_FILES {
                        return suspicious(format!("the form has more than {MAX_FILES} files"));
                    }
                    let name = field.name().unwrap_or("").to_owned();
                    // Like in Django: only the last part of the path, and a file without a name is not a file
                    let file = field.file_name().map(|f| f.rsplit(['/', '\\']).next().unwrap_or("").trim().to_owned());
                    match file {
                        Some(file) => {
                            let data = field.bytes().await.map_err(wrong)?;
                            if !file.is_empty() {
                                ret.files.push((name, File { name: file, data }));
                            }
                        }
                        None => {
                            let data = field.bytes().await.map_err(wrong)?;
                            ret.set(&name, &String::from_utf8_lossy(&data))?;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(ret)
    }
}

/// The uuid in the address of a job of a test suite
pub fn job_uuid(text: &str) -> Res<Uuid> {
    let text = text.to_lowercase();
    py::valid_uuid(&text).ok_or_else(|| Error::Value(format!("job uuid '{text}' is not valid")))
}
