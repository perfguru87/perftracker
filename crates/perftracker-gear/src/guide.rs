//! The guide: `tutorial/README.md` becomes the template of the text of the page. The comments at the top of that file tell what
//! its marks mean
use std::collections::{HashMap, VecDeque};
use std::sync::LazyLock;

use anyhow::{Context, bail, ensure};
use pulldown_cmark::{CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd, TextMergeStream, html};
use regex::{Captures, Regex};

const README: &str = include_str!("../../../tutorial/README.md");
/// The data of the charts. They are drawn by `static/js/pt_guide.js`
pub const CHARTS: &str = include_str!("../../../tutorial/charts.json");
/// The address of the server in the examples
const SITE: &str = "http://localhost:8033";

macro_rules! regex {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}
regex!(ONLY_GITHUB, r"(?s)<!-- github -->.*?<!-- /github -->|<!-- contents -->.*?<!-- /contents -->");
regex!(ONLY_SITE, r"(?s)<!-- site\n(.*?)\n-->");
regex!(CHART, r"(?s)<!-- charts(?: (two|three))?: ([\w -]+) -->.*?<!-- /charts -->");
regex!(TOOLS, r"(?s)<!-- tools -->.*?<!-- /tools -->");
regex!(ABOUT, r"(?s)\A<!--.*?-->");
regex!(CLASS, r"^<!-- class: ([\w -]+?)(?:, label: (.*))? -->\s*$");
regex!(PART, r"<!-- part: (.*?) -->");
regex!(ID, r"^<!-- id: ([\w-]+) -->\s*$");

/// The text of the guide as a template of minijinja
pub fn template() -> anyhow::Result<String> {
    to_template(README).context("tutorial/README.md")
}

fn to_template(markdown: &str) -> anyhow::Result<String> {
    let text = ABOUT.replace(markdown, "");
    let text = ONLY_GITHUB.replace_all(&text, "");
    let text = ONLY_SITE.replace_all(&text, "$1");
    let text = CHART.replace_all(&text, |c: &Captures| {
        let figures: String = c[2].split(' ').map(|name| format!(r#"<figure data-chart="{name}"></figure>"#)).collect();
        c.get(1).map_or_else(|| figures.clone(), |side| format!(r#"<div class="{}">{figures}</div>"#, side.as_str()))
    });
    let text = TOOLS.replace_all(&text, "<!-- tools -->");

    // Nothing in the text is a command of the template
    let text = escape_braces(&to_html(&text)?);
    let mut parts = 0;
    let text = PART.replace_all(&text, |c: &Captures| {
        parts += 1;
        format!("{}<section data-part=\"{}\">", if parts > 1 { "</section>\n" } else { "" }, &c[1])
    });
    let text = text
        .replace("<!-- tools -->", "{% include 'guide_tools.html' %}")
        .replace("<!-- users -->", "{% if users %}")
        .replace("<!-- no users -->", "{% if not users %}")
        .replace("<!-- /users -->", "{% endif %}")
        .replace("<!-- /no users -->", "{% endif %}")
        .replace(&format!("href=\"{SITE}/0/"), "href=\"/{{ project.id }}/")
        .replace(&format!("href=\"{SITE}"), "href=\"")
        .replace(&format!("{SITE}/mcp"), "{{ mcp }}")
        .replace(SITE, "{{ site }}");
    if let Some(at) = text.find("<!--") {
        bail!("unknown mark: {}", text[at..].lines().next().unwrap_or_default());
    }
    ensure!(parts > 0, "no parts");
    Ok(text + "</section>\n")
}

fn escape_braces(html: &str) -> String {
    regex!(BRACES, r"\{[{%#]");
    BRACES.replace_all(html, "{{ '$0' }}").into_owned()
}

fn raw(html: impl Into<String>) -> Event<'static> {
    Event::Html(CowStr::from(html.into()))
}

/// The answers of the checks have the same badges as on the page of a job
fn badge(text: &str) -> Option<char> {
    [
        ("✓", 'p'),
        ("✕ fail", 'd'),
        ("! warning", 'n'),
        ("? unsure", 'u'),
        ("–", 'e'),
        ("☐ Problem", 'o'),
        ("☑ Problem", 'c'),
        ("⊘ Ignored", 'i'),
    ]
    .iter()
    .find(|b| b.0 == text)
    .map(|b| b.1)
}

/// The checkbox of a problem is drawn by the styles, the other icons are letters
fn icon(text: &str) -> String {
    text.replace("☐ ", "<span class=\"cb\" role=\"img\" aria-label=\"Open\"></span>")
        .replace("☑ ", "<span class=\"cb ok\" role=\"img\" aria-label=\"Fixed\"></span>")
}

/// The first tag of a block, with its class from the mark before it
fn open(tag: &str, look: &mut Option<(String, String)>) -> Event<'static> {
    let (class, label) = look.take().unwrap_or_default();
    let class = if class.is_empty() { class } else { format!(" class=\"{class}\"") };
    raw(format!("<{tag}{class}{label}>"))
}

/// The address of a heading on GitHub, it is made from its title. tests/ui/tutorial.js has the same
fn slug(title: &str, seen: &mut HashMap<String, usize>) -> String {
    let title = title.to_lowercase();
    let slug: String =
        title.chars().filter(|c| c.is_alphanumeric() || " _-".contains(*c)).map(|c| if c == ' ' { '-' } else { c }).collect();
    let count = seen.entry(slug.clone()).or_default();
    *count += 1;
    if *count > 1 { format!("{slug}-{}", *count - 1) } else { slug }
}

/// The short ids of the headings by their addresses on GitHub
fn ids(events: &VecDeque<Event>) -> HashMap<String, String> {
    let (mut ids, mut seen) = (HashMap::new(), HashMap::new());
    let (mut id, mut title) = (None, None::<String>);
    for event in events {
        match event {
            Event::Html(text) if ID.is_match(text) => id = ID.captures(text).map(|c| c[1].to_owned()),
            Event::Start(Tag::Heading { .. }) => title = Some(String::new()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(title) = &mut title {
                    title.push_str(text);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let slug = slug(&title.take().unwrap_or_default(), &mut seen);
                if let Some(id) = id.take() {
                    ids.insert(slug, id);
                }
            }
            _ => {}
        }
    }
    ids
}

/// The same HTML as the styles of the guide expect
fn to_html(markdown: &str) -> anyhow::Result<String> {
    let mut events: VecDeque<_> =
        TextMergeStream::new(Parser::new_ext(markdown, Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS)).collect();
    let ids = ids(&events);
    let mut out = Vec::with_capacity(events.len());
    let mut id: Option<String> = None;
    // From the mark 'class' to the block after it
    let mut look: Option<(String, String)> = None;
    let (mut head, mut note, mut links, mut primary) = (false, false, false, false);
    while let Some(mut event) = events.pop_front() {
        if let Event::Start(Tag::Link { dest_url, .. }) = &mut event
            && let Some(slug) = dest_url.strip_prefix('#')
        {
            let id = ids.get(slug).with_context(|| format!("no chapter for the link #{slug}"))?;
            *dest_url = format!("#{id}").into();
        }
        if let Some(id) = &id
            && !matches!(event, Event::Start(Tag::Heading { .. } | Tag::HtmlBlock) | Event::End(TagEnd::HtmlBlock))
        {
            bail!("the id {id} is not before a heading");
        }
        if let Some((class, _)) = &look
            && !matches!(
                event,
                Event::Start(Tag::Paragraph | Tag::List(_) | Tag::Table(_)) | Event::End(TagEnd::HtmlBlock) | Event::Start(Tag::HtmlBlock)
            )
        {
            bail!("nothing can have the class {class}");
        }
        out.push(match event {
            Event::Html(text) if CLASS.is_match(&text) => {
                let c = CLASS.captures(&text).context("class")?;
                look = Some((c[1].into(), c.get(2).map_or(String::new(), |l| format!(" aria-label=\"{}\"", l.as_str()))));
                continue;
            }

            Event::Html(text) if ID.is_match(&text) => {
                id = ID.captures(&text).map(|c| c[1].to_owned());
                continue;
            }

            Event::Start(Tag::Heading { level, .. }) => {
                if let Some(id) = id.take() {
                    raw(format!("<{level} id=\"{id}\">"))
                } else {
                    ensure!(level == HeadingLevel::H1, "a heading has no id, it is before {:?}", events.front());
                    raw(format!("<{level}>"))
                }
            }

            Event::Start(Tag::BlockQuote(_)) => {
                note = true;
                continue;
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                note = false;
                continue;
            }
            Event::Start(Tag::Paragraph) if note => raw("<p class=\"note\">"),
            Event::Start(Tag::Paragraph) => {
                if let Some((class, _)) = &mut look
                    && class.starts_with("gd-links")
                {
                    primary = class.ends_with(" pri");
                    links = true;
                    "gd-links".clone_into(class);
                }
                open("p", &mut look)
            }
            Event::End(TagEnd::Paragraph) => {
                links = false;
                Event::End(TagEnd::Paragraph)
            }
            Event::Text(text) if links && text.trim() == "·" => continue,
            Event::Start(Tag::Link { dest_url, .. }) if links => {
                let class = if std::mem::take(&mut primary) { "b pri" } else { "b" };
                raw(format!("<a class=\"{class}\" href=\"{dest_url}\">"))
            }

            Event::Start(Tag::List(first)) => {
                if matches!(events.get(1), Some(Event::TaskListMarker(_))) {
                    look = Some(("check".into(), String::new()));
                }
                open(if first.is_some() { "ol" } else { "ul" }, &mut look)
            }
            Event::TaskListMarker(_) => continue,

            Event::Start(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Fenced(info))) => {
                let (lang, id) = info.split_once(" id=").map_or((&*info, String::new()), |(lang, id)| (lang, format!(" id=\"{id}\"")));
                ensure!(!lang.is_empty() && !lang.contains(' '), "a code without a language: {info:?}");
                // Without the end of the last line: it would be copied too
                if let Some(Event::Text(code)) = events.front_mut() {
                    *code = code.strip_suffix('\n').unwrap_or(code).to_owned().into();
                }
                raw(format!("<pre data-lang=\"{lang}\"{id}>"))
            }
            Event::End(TagEnd::CodeBlock) => raw("</pre>\n"),

            Event::Start(Tag::Table(_)) => {
                let (class, label) = look.take().unwrap_or_else(|| ("tw".into(), String::new()));
                raw(format!("<div class=\"{class}\"><table{label}>\n"))
            }
            Event::End(TagEnd::Table) => raw("</table></div>\n"),
            Event::Start(Tag::TableHead) => {
                head = true;
                raw("<tr>")
            }
            Event::End(TagEnd::TableHead) => {
                head = false;
                raw("</tr>\n")
            }
            Event::Start(Tag::TableRow) => raw("<tr>"),
            Event::End(TagEnd::TableRow) => raw("</tr>\n"),
            Event::Start(Tag::TableCell) => {
                if let (Some(Event::Text(text)), Some(Event::End(TagEnd::TableCell))) = (events.front(), events.get(1))
                    && let Some(k) = badge(text)
                {
                    let cell = format!("<td><span class=\"va a-{k}\">{}</span>", icon(text));
                    events.pop_front();
                    out.push(raw(cell));
                    continue;
                }
                raw(if head { "<th>" } else { "<td>" })
            }
            Event::End(TagEnd::TableCell) => raw(if head { "</th>" } else { "</td>" }),

            // The styles know <b>
            Event::Start(Tag::Strong) => raw("<b>"),
            Event::End(TagEnd::Strong) => raw("</b>"),
            event => event,
        });
    }
    let mut text = String::new();
    html::push_html(&mut text, out.into_iter());
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::obj;
    use crate::py::J;
    use crate::templates::Templates;

    fn all(regex: &str, text: &str) -> Vec<String> {
        Regex::new(regex).unwrap().captures_iter(text).map(|c| c[1].to_owned()).collect()
    }

    fn page(users: bool) -> String {
        let tools = crate::mcp::about_tools().into_iter();
        let tools = tools.map(|(name, about, changes)| obj! {"name" => name, "about" => about, "changes" => changes});
        let params = obj! {
            "project" => obj! {"id" => 7}, "users" => users, "mcp" => "http://pt/mcp", "site" => "http://pt",
            "tools" => J::List(tools.collect()),
        };
        Templates::new().unwrap().render("guide.html", &params).unwrap()
    }

    #[test]
    fn everything_is_there() {
        for users in [false, true] {
            let page = page(users);
            let main = &page[page.find("<main").unwrap()..page.find("</main>").unwrap()];
            assert_eq!(main.matches("<section").count(), main.matches("</section>").count());
            // Every chapter, every code and every table of README.md
            let own = ONLY_GITHUB.replace_all(README, "");
            let (login, open) = (r"(?s)<!-- users -->.*?<!-- /users -->", r"(?s)<!-- no users -->.*?<!-- /no users -->");
            let own = Regex::new(if users { open } else { login }).unwrap().replace_all(&own, "");
            let own = CHART.replace_all(&own, "");
            assert_eq!(all(r#"<h[23] id="([\w-]+)">"#, main), all(r"(?m)^<!-- id: ([\w-]+) -->\n###? ", &own));
            assert_eq!(all(r"(?s)<(pre) ", main).len() * 2, own.lines().filter(|l| l.starts_with("```")).count());
            assert_eq!(all("<(table)", main).len(), all(r"(?m)^\|(---\|)+$", &own).len());

            let mut ids = all(r#"\bid="([^"]+)""#, &page);
            for link in all(r##"href="#([^"]+)""##, main) {
                assert!(ids.contains(&link), "#{link}");
            }
            let count = ids.len();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), count);
            // "***" is what the library sends in place of a password
            let left = main.replace("<code>***</code>", "");
            for mark in ["localhost:8033", "<!--", "{{", "**"] {
                assert!(!left.contains(mark), "{mark}");
            }
            assert!(main.contains(r#"<a href="/7/job/">"#) && main.contains(r#"<code id="mcp-url">http://pt/mcp</code>"#));
            assert_eq!(main.contains("YOUR_TOKEN"), users);
            assert_eq!(main.contains("There is no login on this site"), !users);
        }
    }

    #[test]
    fn charts() {
        let mut used = all(r#"data-chart="([\w-]+)""#, &template().unwrap());
        let data: serde_json::Map<String, serde_json::Value> = serde_json::from_str(CHARTS).unwrap();
        let mut known: Vec<_> = data.keys().cloned().collect();
        used.sort_unstable();
        known.sort_unstable();
        assert_eq!(used, known);
        // It is inside of <script>
        assert!(!CHARTS.contains('<'));
    }

    #[test]
    fn marks() {
        let html = |text: &str| to_template(&format!("<!-- about -->\n<!-- part: A -->\n\n{text}"));
        let has = |text: &str, part: &str| {
            let ret = html(text).unwrap();
            assert!(ret.contains(part), "{ret}");
        };
        has("<!-- id: x -->\n## The `x` {{ y }}", "<h2 id=\"x\">The <code>x</code> {{ '{{' }} y }}</h2>");
        // The same titles have different addresses
        has("<!-- id: x -->\n## A, `b`?\n\n<!-- id: y -->\n## A b\n\n[c](#a-b) [d](#a-b-1)", "<a href=\"#x\">c</a> <a href=\"#y\">d</a>");
        has("<!-- class: keys -->\n1. **a**", "<ol class=\"keys\">\n<li><b>a</b></li>");
        has("- [ ] a\n- [ ] b", "<ul class=\"check\">");
        has("> **a** b", "<p class=\"note\"><b>a</b> b</p>");
        has(
            "| a |\n|---|\n| ☑ Problem |",
            "<span class=\"va a-c\"><span class=\"cb ok\" role=\"img\" aria-label=\"Fixed\"></span>Problem</span>",
        );
        has("| a |\n|---|\n| ✕ fail |", "<tr><td><span class=\"va a-d\">✕ fail</span></td></tr>");
        has("```bash\na < b\n```", "<pre data-lang=\"bash\">a &lt; b</pre>");
        for bad in
            ["## No id", "<!-- clas: x -->\na", "<!-- class: x -->\n<!-- id: x -->\n## a", "<!-- id: x -->\na", "[a](#b)", "```\na\n```"]
        {
            assert!(html(bad).is_err(), "{bad}");
        }
    }

    /// The list of the tools of MCP in README.md. `UPDATE_TUTORIAL=1` writes it
    #[test]
    fn tools() {
        let rows = crate::mcp::about_tools().into_iter().map(|(name, about, changes)| {
            let about = about.replace('|', "\\|").replace('*', "\\*").replace('_', "\\_").replace('<', "&lt;");
            format!("| `{name}` | {about} | {} |\n", if changes { "**Yes**" } else { "No" })
        });
        let table = format!("| Tool | What it does | Changes something |\n|---|---|---|\n{}", rows.collect::<String>());
        let expected = TOOLS.replace(README, regex::NoExpand(&format!("<!-- tools -->\n{table}<!-- /tools -->")));
        if std::env::var_os("UPDATE_TUTORIAL").is_some() {
            std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tutorial/README.md"), &*expected).unwrap();
        } else {
            assert!(expected == README, "run UPDATE_TUTORIAL=1 cargo test -p perftracker-gear --lib guide");
        }
    }
}
