//! Everything a person can do with Rolica, once.
//!
//! The window calls these over HTTP and the terminal builds its commands from the same list, so
//! neither can do something the other cannot.
use crate::{
    config::{self, Access},
    context,
    db::blocking,
    engine::Engine,
    harness::clip,
    hooks::{EVENTS, Hook},
    model::*,
    oauth, os,
    roles::Role,
    sandbox,
    store::{Values, What},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum K {
    Text,
    /// Several texts.
    List,
    Flag,
    Number,
    /// A file or folder on this machine.
    Path,
    /// `NAME=VALUE`, several.
    Pairs,
    /// Anything, as JSON.
    Json,
}
use K::{Flag, Json, List, Number, Pairs, Text};

pub struct Arg {
    pub name: &'static str,
    pub about: &'static str,
    pub kind: K,
    pub need: bool,
}
pub struct Action {
    pub name: &'static str,
    pub about: &'static str,
    pub args: &'static [Arg],
}

const fn must(name: &'static str, about: &'static str) -> Arg {
    Arg { name, about, kind: Text, need: true }
}
const fn may(name: &'static str, kind: K, about: &'static str) -> Arg {
    Arg { name, about, kind, need: false }
}
const fn act(name: &'static str, about: &'static str, args: &'static [Arg]) -> Action {
    Action { name, about, args }
}

const PROJECT: Arg = may("project", Text, "Tên, mã hoặc thư mục của dự án; bỏ trống là \"Không dự án\"");
const MISSION: Arg = must("id", "Mã nhiệm vụ, hoặc `last` cho nhiệm vụ mới nhất");
const ROLE: Arg = must("name", "Tên vai trò");

pub const ACTIONS: &[Action] = &[
    act("chat.send", "Nhắn cho trưởng nhóm: giao việc, hỏi, góp ý", &[must("text", "Nội dung"), PROJECT]),
    act("chat.read", "Xem các tin nhắn gần đây", &[PROJECT, may("count", Number, "Số tin, mặc định 20")]),
    act("chat.stop", "Dừng lượt đang chạy của trưởng nhóm", &[PROJECT]),
    act("chat.release", "Lấy lại quyền trưởng nhóm từ một phiên bên ngoài", &[PROJECT]),
    act("question.list", "Các câu trưởng nhóm đang chờ bạn trả lời", &[]),
    act("question.answer", "Trả lời một câu hỏi", &[must("id", "Mã câu hỏi"), must("text", "Câu trả lời")]),
    act("project.list", "Các dự án", &[]),
    act("project.add", "Thêm một thư mục có sẵn làm dự án", &[Arg { name: "path", about: "Đường dẫn thư mục", kind: K::Path, need: true }]),
    act(
        "project.new",
        "Tạo dự án mới",
        &[
            must("name", "Tên dự án"),
            may("parent", K::Path, "Thư mục chứa, mặc định ~/Rolica"),
            may("git", Flag, "Quản lý bằng Git, cho dự án lập trình"),
        ],
    ),
    act(
        "project.edit",
        "Đổi cài đặt của một dự án",
        &[
            must("project", "Tên hoặc mã dự án"),
            may("name", Text, "Tên mới"),
            may("checks", List, "Lệnh kiểm tra phải đạt trước khi nhận kết quả"),
            may("setup", List, "Lệnh chuẩn bị bản sao mới"),
            may("links", List, "Thư mục phụ thuộc dùng chung"),
            may("archived", Flag, "Ẩn khỏi danh sách"),
        ],
    ),
    act("project.notes", "Những gì các agent đã ghi nhớ về dự án", &[PROJECT]),
    act("project.open", "Mở thư mục của dự án trên máy", &[PROJECT, may("path", Text, "Một tệp hoặc thư mục bên trong")]),
    act("mission.list", "Các nhiệm vụ", &[PROJECT, may("all", Flag, "Cả những nhiệm vụ đã xong")]),
    act("mission.show", "Kế hoạch, tiến độ và kết quả của một nhiệm vụ", &[MISSION]),
    act("mission.approve", "Duyệt kế hoạch để đội bắt đầu", &[MISSION, may("version", Number, "Bản kế hoạch bạn đã xem")]),
    act(
        "mission.reject",
        "Không duyệt kế hoạch; có góp ý thì trưởng nhóm sửa lại",
        &[MISSION, may("text", Text, "Góp ý"), may("version", Number, "Bản kế hoạch bạn đã xem")],
    ),
    act("mission.diff", "Những gì đã thay đổi trong một nhiệm vụ", &[MISSION]),
    act(
        "mission.preview",
        "Lấy địa chỉ để mở một tệp kết quả",
        &[MISSION, may("path", Text, "Đường dẫn của tệp"), may("project", Text, "Mã dự án, khi nhiệm vụ làm ở nhiều nơi")],
    ),
    act("mission.accept", "Nhận kết quả vào dự án", &[MISSION, may("version", Text, "Bản kết quả bạn đã xem")]),
    act(
        "mission.changes",
        "Yêu cầu sửa kết quả",
        &[MISSION, may("text", Text, "Điều cần sửa"), may("comments", Json, "Góp ý theo dòng: [{file, line, text}]")],
    ),
    act("mission.undo", "Hoàn tác một kết quả đã nhận", &[MISSION]),
    act("mission.pause", "Tạm dừng", &[MISSION]),
    act("mission.resume", "Chạy tiếp", &[MISSION]),
    act("mission.cancel", "Huỷ nhiệm vụ", &[MISSION]),
    act("mission.older", "Các nhiệm vụ cũ hơn", &[must("project", "Mã dự án"), must("before", "Mã nhiệm vụ đầu trang trước")]),
    act(
        "mission.assign",
        "Chọn ai làm một việc: vai trò, CLI, model",
        &[MISSION, must("task", "Khoá của việc"), may("role", Text, "Vai trò"), may("cli", Text, "CLI"), may("model", Text, "Model")],
    ),
    act("task.diff", "Thay đổi của một việc", &[must("id", "Mã việc")]),
    act("task.retry", "Làm lại một việc với hướng dẫn mới", &[must("id", "Mã việc"), may("text", Text, "Hướng dẫn")]),
    act("run.log", "Nhật ký của một lần agent chạy", &[must("id", "Mã lần chạy"), may("before", Number, "Trước dòng này")]),
    act("run.stop", "Dừng một agent; việc của nó được giao lại", &[must("id", "Mã lần chạy")]),
    act("role.list", "Các vai trò và kết quả làm việc của từng vai trò", &[]),
    act("role.show", "Mô tả đầy đủ của một vai trò", &[ROLE]),
    act(
        "role.save",
        "Tạo hoặc sửa vai trò; phần không ghi giữ nguyên",
        &[
            ROLE,
            may("title", Text, "Tên hiển thị"),
            may("description", Text, "Khi nào dùng, khi nào không"),
            may("access", Text, "read: chỉ xem; verify: chạy thử trong bản sao; write: được sửa"),
            may("gate", Flag, "Là người kiểm duyệt việc của người khác"),
            may("body", Text, "Hướng dẫn, gồm ## Mission, ## Method, ## Quality bar, ## Limits; hoặc cả tệp vai trò"),
            may("harnesses", List, "CLI theo thứ tự ưu tiên"),
            may("models", Pairs, "Model cho từng CLI: claude=opus"),
            may("effort", Text, "low, medium hoặc high"),
            may("skills", List, "Skill"),
            may("mcps", List, "MCP server"),
            may("plugins", List, "Plugin"),
            may("tools", List, "Chỉ được dùng các công cụ này, ví dụ shell(git *)"),
            may("deny", List, "Không được dùng các công cụ này"),
            may("paths", List, "Chỉ được sửa trong các đường dẫn này: tệp, thư mục (docs/) hoặc mẫu (**/*.md)"),
        ],
    ),
    act("role.history", "Các bản trước của một vai trò", &[ROLE]),
    act("role.revert", "Quay lại một bản trước", &[ROLE, Arg { name: "version", about: "Số bản", kind: Number, need: true }]),
    act("role.remove", "Xoá vai trò bạn đã tạo", &[ROLE]),
    act("store.list", "Skill, MCP server và plugin đã cài", &[]),
    act("store.search", "Tìm thứ để cài", &[may("words", Text, "Từ khoá")]),
    act(
        "store.look",
        "Xem một nguồn có gì trước khi cài",
        &[must("source", "Trang web, chủ/kho GitHub, thư mục, tệp, npm:gói, pypi:gói hoặc cấu hình MCP")],
    ),
    act(
        "store.add",
        "Cài từ một nguồn",
        &[
            must("source", "Nguồn, hoặc mã stg_… từ store.look"),
            may("names", List, "Chỉ các mục này"),
            may("values", Pairs, "Khoá và cài đặt mà nó cần"),
            may("replace", Flag, "Thay thế mục cùng tên"),
        ],
    ),
    act("store.remove", "Gỡ khỏi kho", &[must("name", "Tên"), may("what", Text, "skill, mcp hoặc plugin, khi trùng tên")]),
    act(
        "store.update",
        "Tải lại bản mới từ nguồn cũ",
        &[may("name", Text, "Tên; bỏ trống là tất cả"), may("what", Text, "skill, mcp hoặc plugin, khi trùng tên")],
    ),
    act(
        "store.set",
        "Đặt khoá và cài đặt cho một MCP server hoặc plugin",
        &[must("name", "Tên"), Arg { name: "values", about: "TÊN=GIÁ TRỊ; để trống giá trị để xoá", kind: Pairs, need: true }],
    ),
    act("store.try", "Chạy thử một MCP server và liệt kê công cụ của nó", &[must("name", "Tên")]),
    act(
        "store.tune",
        "Giới hạn công cụ và thư mục của một MCP server",
        &[must("name", "Tên"), may("tools", List, "Chỉ các công cụ này"), may("write", List, "Thư mục nó được sửa")],
    ),
    act("store.login", "Đăng nhập một MCP server trên web", &[must("name", "Tên")]),
    act("store.logout", "Bỏ đăng nhập một MCP server", &[must("name", "Tên")]),
    act("skill.show", "Nội dung một skill", &[must("name", "Tên")]),
    act("skill.save", "Viết hoặc sửa một skill", &[must("name", "Tên"), must("about", "Dùng khi nào"), must("body", "Nội dung Markdown")]),
    act("hook.list", "Các hook và những sự kiện có thể dùng", &[]),
    act(
        "hook.save",
        "Thêm hoặc sửa một hook",
        &[
            must("on", "Sự kiện, xem hook.list"),
            may("name", Text, "Tên"),
            may("run", Text, "Lệnh cần chạy; nhận JSON, mã thoát 2 là từ chối"),
            may("url", Text, "Địa chỉ nhận JSON"),
            may("text", Text, "Lời nhắc gửi cho agent"),
            may("tool", Text, "Chỉ với công cụ này, ví dụ shell(rm *)"),
            may("role", Text, "Chỉ với vai trò này"),
            may("project", Text, "Chỉ với dự án này"),
            may("cli", Text, "Chỉ với CLI này"),
            may("timeout", Number, "Số giây tối đa"),
            may("off", Flag, "Tạm tắt"),
        ],
    ),
    act("hook.remove", "Xoá một hook", &[must("name", "Tên")]),
    act("hook.test", "Chạy thử một hook với dữ liệu mẫu", &[must("name", "Tên")]),
    act("cli.list", "Các CLI, hạn mức còn lại và model", &[]),
    act("cli.check", "Kiểm tra lại các CLI và hạn mức ngay", &[]),
    act("cli.retry", "Dùng lại một CLI đang bị tạm ngưng", &[must("name", "Tên CLI")]),
    act("proposal.list", "Các đề xuất đang chờ bạn quyết định", &[]),
    act("proposal.accept", "Đồng ý một đề xuất", &[must("id", "Mã đề xuất"), may("values", Pairs, "Khoá mà thứ cần cài đòi hỏi")]),
    act("proposal.decline", "Từ chối một đề xuất", &[must("id", "Mã đề xuất")]),
    act("setup.status", "Những gì cần có trên máy và đã có đến đâu", &[]),
    act(
        "setup.install",
        "Tải và cài từ nhà phát hành: git, claude, codex, agy, copilot, opencode, node, uv, app",
        &[Arg { name: "names", about: "Tên các thứ cần cài hoặc cập nhật", kind: List, need: true }],
    ),
    act("setup.login", "Mở cửa sổ đăng nhập của một CLI", &[must("name", "Tên CLI")]),
    act("settings.show", "Mọi cài đặt", &[]),
    act(
        "settings.set",
        "Đổi một cài đặt",
        &[must("key", "Tên, ví dụ max_agents hoặc harness.claude.model"), may("value", Json, "Giá trị; bỏ trống để về mặc định")],
    ),
    act("rules.show", "Quy tắc chung cho mọi agent", &[]),
    act("rules.set", "Viết lại quy tắc chung", &[must("text", "Nội dung")]),
    act("backup.now", "Sao lưu dữ liệu ngay", &[]),
    act("doctor.run", "Kiểm tra máy: Git, giới hạn an toàn, CLI, vai trò, kho", &[]),
    act("files.list", "Các thư mục trong một thư mục, để chọn", &[may("path", K::Path, "Đường dẫn, mặc định thư mục cá nhân")]),
];

/// Arguments of one call.
struct A<'a>(&'a Value);
impl A<'_> {
    fn text(&self, k: &str) -> Result<&str> {
        self.opt(k).with_context(|| format!("thiếu {k}"))
    }
    fn opt(&self, k: &str) -> Option<&str> {
        self.0[k].as_str().map(str::trim).filter(|s| !s.is_empty())
    }
    fn list(&self, k: &str) -> Option<Vec<String>> {
        match &self.0[k] {
            Value::Array(a) => Some(a.iter().filter_map(|s| s.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            Value::String(s) => Some(s.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()),
            _ => None,
        }
    }
    fn flag(&self, k: &str) -> Option<bool> {
        self.0[k].as_bool()
    }
    fn number(&self, k: &str) -> Option<i64> {
        self.0[k].as_i64().or_else(|| self.0[k].as_str()?.parse().ok())
    }
    fn pairs(&self, k: &str) -> Values {
        let line = |s: &str| s.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string()));
        match &self.0[k] {
            Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect(),
            Value::Array(a) => a.iter().filter_map(|s| line(s.as_str()?)).collect(),
            _ => Values::new(),
        }
    }
}

impl Engine {
    /// A project as people name it.
    pub fn find_project(&self, name: Option<&str>) -> Result<Project> {
        let Some(name) = name else { return self.project(DESK) };
        let path = os::real(&os::expand(name, &self.paths.home)).ok().map(|p| p.to_string_lossy().into_owned());
        let all = self.db.list::<Project>("", "")?;
        let hits: Vec<&Project> = all.iter().filter(|p| p.id == name || p.name == name || path.as_ref() == Some(&p.path)).collect();
        match hits.as_slice() {
            [p] => Ok((*p).clone()),
            [] => bail!("không có dự án {name}"),
            _ => bail!("có nhiều dự án tên {name}; hãy dùng mã của nó"),
        }
    }

    fn find_mission(&self, id: &str) -> Result<Mission> {
        if id == "last" {
            return self.db.list::<Mission>("", "")?.into_iter().max_by_key(|m| m.created).context("chưa có nhiệm vụ nào");
        }
        self.db.find::<Mission>(id)?.with_context(|| format!("không có nhiệm vụ {id}"))
    }

    /// Things in the open that the page shows at once.
    fn roles_changed(&self) {
        self.db.publish(json!({"type":"roles"}));
    }
}

fn work(e: &Engine, m: &Mission) -> Result<Value> {
    let (tasks, runs) = (e.db.list::<Task>(&m.project, &m.id)?, e.db.list::<Run>(&m.project, &m.id)?);
    Ok(json!({"mission":m,"task":tasks,"run":runs,"note":e.notes(&m.id, &m.project)}))
}

/// Work that takes long or waits for others, off the threads that serve everybody.
async fn slow<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await?
}

pub async fn run(e: &Arc<Engine>, name: &str, args: &Value) -> Result<Value> {
    let a = A(args);
    let ok = || Ok(json!({"ok":true}));
    let store = || e.roles.store.clone();
    match name {
        "chat.send" => {
            let p = e.find_project(a.opt("project"))?;
            e.user_says(&p.id, a.text("text")?)?;
            Ok(json!({"project":p.id}))
        }
        "chat.read" => {
            let p = e.find_project(a.opt("project"))?;
            Ok(json!(e.db.newest::<Message>(&p.id, a.number("count").unwrap_or(20).clamp(1, 1000) as usize)?))
        }
        "chat.stop" => {
            let p = e.find_project(a.opt("project"))?;
            e.stop_runs(|l| l.project == p.id && l.task.is_empty());
            ok()
        }
        "chat.release" => {
            e.release_lead(&e.find_project(a.opt("project"))?.id, "Bạn đã giao lại dự án cho trưởng nhóm của Rolica.")?;
            ok()
        }
        "question.list" => Ok(json!(e.db.list::<Question>("", "")?.into_iter().filter(|q| q.answer.is_none()).collect::<Vec<_>>())),
        "question.answer" => {
            e.answer(a.text("id")?, a.text("text")?)?;
            ok()
        }

        "project.list" => Ok(json!(e.db.list::<Project>("", "")?.into_iter().filter(|p| !p.archived).collect::<Vec<_>>())),
        "project.add" => Ok(json!(e.add_project(&os::expand(a.text("path")?, &e.paths.home)).await?)),
        "project.new" => {
            let parent = a.opt("parent").map(|s| os::expand(s, &e.paths.home));
            Ok(json!(e.create_project(a.text("name")?, parent.as_deref(), a.flag("git").unwrap_or(false)).await?))
        }
        "project.edit" => {
            let p = e.find_project(Some(a.text("project")?))?;
            Ok(json!(e.db.update::<Project>(&p.id, |p| {
                if let Some(n) = a.opt("name") {
                    p.name = n.into();
                }
                for (to, k) in [(&mut p.checks, "checks"), (&mut p.setup, "setup")] {
                    if let Some(v) = a.list(k) {
                        *to = v;
                    }
                }
                if let Some(v) = a.list("links") {
                    p.links = v.into_iter().filter(|l| Path::new(l).is_relative() && !l.split(['/', '\\']).any(|c| c == "..")).collect();
                }
                if let Some(v) = a.flag("archived").filter(|_| p.kind != Kind::Desk) {
                    p.archived = v;
                }
            })?))
        }
        "project.notes" => {
            let p = e.find_project(a.opt("project"))?;
            Ok(json!(context::load(&e.repo(&p), &format!("refs/heads/{}", p.base_branch)).await?))
        }
        "project.open" => {
            let p = e.find_project(a.opt("project"))?;
            let root = os::real(Path::new(&p.path)).with_context(|| format!("không tìm thấy {}", p.path))?;
            let at = match a.opt("path") {
                Some(rel) => os::real(&root.join(rel)).with_context(|| format!("không tìm thấy {rel}"))?,
                None => root.clone(),
            };
            ensure!(at.starts_with(&root), "đường dẫn nằm ngoài dự án");
            // Only show; a file made by an agent is never started from here.
            os::open_path(if at.is_dir() { &at } else { at.parent().unwrap_or(&root) })?;
            ok()
        }

        "mission.list" => {
            let p = a.opt("project").map(|p| e.find_project(Some(p))).transpose()?;
            let all = a.flag("all").unwrap_or(false);
            Ok(json!(
                e.db.list::<Mission>(p.as_ref().map_or("", |p| &p.id), "")?.into_iter().filter(|m| all || m.status.is_open()).collect::<Vec<_>>()
            ))
        }
        "mission.show" => work(e, &e.find_mission(a.text("id")?)?),
        "mission.approve" => {
            let m = e.find_mission(a.text("id")?)?;
            e.approve_plan(&m.id, a.number("version").map_or(m.plan_version, |v| v as u32)).await?;
            ok()
        }
        "mission.reject" => {
            e.reject_plan(&e.find_mission(a.text("id")?)?.id, a.number("version").map(|v| v as u64), a.opt("text").unwrap_or(""))?;
            ok()
        }
        "mission.diff" => {
            let m = e.find_mission(a.text("id")?)?;
            let parts: Vec<Value> = e
                .mission_diff(&m)
                .await?
                .into_iter()
                .map(|(p, d)| json!({"project":p.id,"name":p.name,"kind":p.kind,"diff":clip(&d, 3_000_000),"cut":d.len() > 3_000_000}))
                .collect();
            Ok(json!({"version":m.review,"parts":parts}))
        }
        "mission.preview" => {
            let m = e.find_mission(a.text("id")?)?;
            let project = a.opt("project").or(m.parts.first().map(|p| p.project.as_str())).context("nhiệm vụ này không có tệp nào")?.to_string();
            ensure!(m.part(&project).is_some(), "nhiệm vụ này không làm trong dự án đó");
            let mut all = e.previews.lock().unwrap();
            let token = match all.iter().find(|v| v.1 == m.id && v.2 == project) {
                Some(v) => v.0.clone(),
                None => {
                    let t = crate::engine::random_token();
                    all.push((t.clone(), m.id.clone(), project));
                    if all.len() > 200 {
                        all.remove(0);
                    }
                    t
                }
            };
            Ok(
                json!({"url":format!("{}/view/{token}/{}", e.base_url.replace("127.0.0.1", crate::api::HOST), a.opt("path").unwrap_or("").split('/').map(crate::oauth::enc).collect::<Vec<_>>().join("/"))}),
            )
        }
        "mission.accept" => {
            let m = e.find_mission(a.text("id")?)?;
            let version = a.opt("version").unwrap_or(&m.review).to_string();
            Ok(json!({"result":e.merge(&m.id, &version).await?}))
        }
        "mission.changes" => {
            let comments = args["comments"].as_array().map(Vec::as_slice).unwrap_or(&[]);
            e.request_changes(&e.find_mission(a.text("id")?)?.id, a.opt("text").unwrap_or(""), comments)?;
            ok()
        }
        "mission.undo" => {
            e.undo(&e.find_mission(a.text("id")?)?.id).await?;
            ok()
        }
        "mission.pause" | "mission.resume" => {
            e.pause(&e.find_mission(a.text("id")?)?.id, name == "mission.pause")?;
            ok()
        }
        "mission.cancel" => {
            e.cancel_mission(&e.find_mission(a.text("id")?)?.id).await?;
            ok()
        }
        "mission.older" => {
            let (missions, next) = page_of(e.db.list::<Mission>(a.text("project")?, "")?, Some(a.text("before")?));
            let (tasks, runs) = work_of(e, &missions)?;
            Ok(json!({"mission":missions,"task":tasks,"run":runs,"older":next}))
        }
        "mission.assign" => {
            Ok(json!(e.assign(&e.find_mission(a.text("id")?)?.id, a.text("task")?, a.opt("role"), args["cli"].as_str(), args["model"].as_str())?))
        }
        "task.diff" => {
            let t = e.db.get::<Task>(a.text("id")?)?;
            Ok(json!({"diff":clip(&e.task_diff(&t).await?, 1_000_000)}))
        }
        "task.retry" => {
            e.retry_task(&e.db.get::<Task>(a.text("id")?)?, &a.opt("text").map(|t| format!("(from the user) {t}")).unwrap_or_default())?;
            ok()
        }
        "run.log" => Ok(json!({"entries":e.db.logs(a.text("id")?, a.number("before").unwrap_or(i64::MAX), 300)?})),
        "run.stop" => {
            let id = a.text("id")?;
            ensure!(e.live.lock().unwrap().contains_key(id), "agent này không còn chạy");
            e.live.lock().unwrap().get(id).map(|l| l.ctl.send(crate::harness::Ctl::Stop));
            ok()
        }

        "role.list" => {
            let (roles, errors) = e.roles.all();
            Ok(json!({"roles":roles,"errors":errors,"stats":e.role_stats()?}))
        }
        "role.show" => Ok(json!(e.roles.get(a.text("name")?)?)),
        "role.save" => {
            let name = a.text("name")?;
            let mut had = e.roles.get(name).unwrap_or_else(|_| Role { name: name.into(), ..Default::default() });
            // A whole role file, such as one from somebody else.
            let file = a.opt("body").filter(|b| b.starts_with("+++")).map(Role::parse).transpose()?;
            let whole = file.is_some();
            if let Some(f) = file {
                ensure!(f.name == name, "tệp này mô tả vai trò {}", f.name);
                had = f;
            }
            let list = |k: &str, had: &Vec<String>| a.list(k).unwrap_or_else(|| had.clone());
            // An empty text is a wish to clear it, a missing one is not.
            let text = |k: &str, had: &str| args[k].as_str().map(str::trim).unwrap_or(had).to_string();
            let r = Role {
                title: text("title", if had.title.is_empty() { name } else { &had.title }),
                description: text("description", &had.description),
                access: match a.opt("access") {
                    Some(x) => serde_json::from_value(json!(x)).context("access phải là read, verify hoặc write")?,
                    None => had.access,
                },
                gate: a.flag("gate").unwrap_or(had.gate),
                body: if whole { had.body.clone() } else { text("body", &had.body) },
                harnesses: list("harnesses", &had.harnesses),
                models: if args["models"].is_null() {
                    had.models.clone()
                } else {
                    a.pairs("models").into_iter().filter(|(_, v)| !v.is_empty()).collect()
                },
                effort: text("effort", &had.effort),
                skills: list("skills", &had.skills),
                mcps: list("mcps", &had.mcps),
                plugins: list("plugins", &had.plugins),
                tools: list("tools", &had.tools),
                deny: list("deny", &had.deny),
                paths: list("paths", &had.paths),
                by: "user".into(),
                why: String::new(),
                ..had
            };
            let r = blocking(|| e.roles.save(r))?;
            e.roles_changed();
            Ok(json!(r))
        }
        "role.history" => Ok(json!(e.roles.history(a.text("name")?))),
        "role.revert" => {
            let r = e.roles.revert(a.text("name")?, a.number("version").context("thiếu version")? as u32)?;
            e.roles_changed();
            Ok(json!(r))
        }
        "role.remove" => {
            e.roles.remove(a.text("name")?)?;
            e.roles_changed();
            ok()
        }

        "store.list" => {
            let s = store();
            let (items, errors) = slow(move || Ok(s.items())).await?;
            let signed: Vec<&str> =
                items.iter().filter(|i| i.what == What::Mcp && oauth::has(&e.roles.store, &i.name)).map(|i| i.name.as_str()).collect();
            let used = |i: &crate::store::Item| -> Vec<String> {
                let has = |r: &Role| match i.what {
                    What::Skill => r.skills.contains(&i.name),
                    What::Mcp => r.mcps.contains(&i.name),
                    What::Plugin => r.plugins.contains(&i.name),
                };
                e.roles.all().0.iter().filter(|r| has(r)).map(|r| r.name.clone()).collect()
            };
            let used: std::collections::BTreeMap<String, Vec<String>> =
                items.iter().map(|i| (format!("{}:{}", i.what, i.name), used(i))).filter(|(_, v)| !v.is_empty()).collect();
            Ok(json!({"items":items,"errors":errors,"signed_in":signed,"used_by":used}))
        }
        "store.search" => {
            let (s, words, lists) = (store(), a.opt("words").unwrap_or("").to_string(), e.cfg.marketplaces.clone());
            let (list, errors) = slow(move || Ok(s.search(&words, &lists))).await?;
            Ok(json!({"list":list.into_iter().take(200).collect::<Vec<_>>(),"errors":errors}))
        }
        "store.look" => {
            let (s, source) = (store(), a.text("source")?.to_string());
            Ok(json!(slow(move || s.look(&source)).await?))
        }
        "store.add" => {
            let (s, source, names, values, replace) =
                (store(), a.text("source")?.to_string(), a.list("names").unwrap_or_default(), a.pairs("values"), a.flag("replace").unwrap_or(false));
            let got = slow(move || {
                let id = if s.waits(&source) {
                    source
                } else {
                    let f = s.look(&source)?;
                    ensure!(!f.offers.is_empty(), "đó là một danh sách nhiều thứ; hãy chọn một nguồn trong đó bằng `store search` hoặc `store look`");
                    f.id
                };
                s.take(&id, &names, &values, "user", replace)
            })
            .await?;
            e.roles_changed();
            Ok(json!(got))
        }
        "store.remove" => {
            let name = a.text("name")?;
            let what = e.roles.store.kind_of(name, a.opt("what"))?;
            blocking(|| e.roles.store.remove(what, name))?;
            e.roles_changed();
            ok()
        }
        "store.update" => {
            let s = store();
            let one = a.opt("name").map(|n| Ok::<_, anyhow::Error>((s.kind_of(n, a.opt("what"))?, n.to_string()))).transpose()?;
            let r = slow(move || {
                let all = match one {
                    Some(x) => vec![x],
                    None => s
                        .items()
                        .0
                        .into_iter()
                        .filter(|i| i.origin.at.is_some() && !i.origin.source.starts_with("viết"))
                        .map(|i| (i.what, i.name))
                        .collect(),
                };
                Ok(all
                    .into_iter()
                    .map(|(w, n)| match s.update(w, &n) {
                        Ok(new) => json!({"what":w,"name":n,"updated":new}),
                        Err(e) => json!({"what":w,"name":n,"error":crate::plain::error(&e)}),
                    })
                    .collect::<Vec<_>>())
            })
            .await?;
            e.roles_changed();
            Ok(json!(r))
        }
        "store.set" => {
            let name = a.text("name")?;
            ensure!(e.roles.store.has(What::Mcp, name) || e.roles.store.has(What::Plugin, name), "kho không có {name}");
            blocking(|| e.roles.store.set_values(name, &a.pairs("values")))?;
            e.roles_changed();
            ok()
        }
        "store.try" => {
            let tools = e.try_server(a.text("name")?).await?;
            Ok(json!(tools.iter().map(|t| json!({"name":t["name"],"about":clip(t["description"].as_str().unwrap_or(""), 600)})).collect::<Vec<_>>()))
        }
        "store.tune" => {
            blocking(|| e.roles.store.tune(a.text("name")?, a.list("tools"), a.list("write")))?;
            ok()
        }
        "store.login" => {
            let (s, name, base) = (store(), a.text("name")?.to_string(), e.base_url.clone());
            Ok(json!({"url":slow(move || oauth::begin(&s, &name, &base)).await?}))
        }
        "store.logout" => {
            oauth::forget(&e.roles.store, a.text("name")?)?;
            e.roles_changed();
            ok()
        }
        "skill.show" => {
            let name = a.text("name")?;
            let d = e.roles.store.skill_dir(name, None).with_context(|| format!("không có skill {name}"))?;
            let text = std::fs::read_to_string(d.join("SKILL.md"))?;
            let (head, body) = crate::store::front(&text);
            Ok(json!({"name":name,"about":head.get("description"),"body":body,"path":d,"own":d.starts_with(e.paths.skills())}))
        }
        "skill.save" => {
            blocking(|| e.roles.store.write_skill(a.text("name")?, a.text("about")?, a.text("body")?, "user"))?;
            e.roles_changed();
            ok()
        }

        "hook.list" => {
            let events: Vec<Value> = EVENTS.iter().map(|(n, about, refuse)| json!({"name":n,"about":about,"may_refuse":refuse})).collect();
            Ok(json!({"hooks":e.hooks()?,"events":events}))
        }
        "hook.save" => {
            let mut v = args.clone();
            if let Some(o) = v.as_object_mut() {
                o.retain(|_, v| !v.is_null());
            }
            e.save_hook(serde_json::from_value::<Hook>(v).context("hook")?)?;
            ok()
        }
        "hook.remove" => {
            e.remove_hook(a.text("name")?)?;
            ok()
        }
        "hook.test" => {
            let name = a.text("name")?;
            let h = e.hooks()?.into_iter().find(|h| h.name == name).with_context(|| format!("không có hook {name}"))?;
            let (code, out, err) = e.try_hook(&h).await?;
            Ok(json!({"code":code,"out":clip(&out, 4000),"err":clip(&err, 4000)}))
        }

        "cli.list" => {
            let used = e.used_tokens()?;
            Ok(json!(e.db.list::<HarnessState>("", "")?.into_iter().map(|h| json!({"cli":h,"tokens":used.get(&h.name)})).collect::<Vec<_>>()))
        }
        "cli.check" => {
            e.probe_all().await;
            e.poke();
            Ok(json!(e.db.list::<HarnessState>("", "")?))
        }
        "cli.retry" => {
            let name = a.text("name")?;
            ensure!(e.cfg.harness.contains_key(name), "không có CLI tên {name}");
            e.probe_all().await;
            e.retry_harness(name)?;
            ok()
        }

        "proposal.list" => Ok(json!(e.db.list::<Proposal>("", "")?.into_iter().filter(|p| p.status == "open").collect::<Vec<_>>())),
        "proposal.accept" | "proposal.decline" => {
            e.decide_proposal(a.text("id")?, name == "proposal.accept", &a.pairs("values"))?;
            ok()
        }

        "setup.status" => e.setup_status().await,
        "setup.install" => {
            e.setup_install(&a.list("names").unwrap_or_default())?;
            ok()
        }
        "setup.login" => {
            e.setup_login(a.text("name")?)?;
            ok()
        }

        "settings.show" => settings(e),
        "settings.set" => {
            let key = a.text("key")?;
            let file = e.paths.config.join("config.toml");
            // From the terminal everything arrives as text.
            let value = match &args["value"] {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!(s)),
                v => v.clone(),
            };
            let text = std::fs::read_to_string(&file)?;
            let new = config::change(&text, key, &value).or_else(|er| match &args["value"] {
                Value::String(s) if !value.is_string() => config::change(&text, key, &json!(s)),
                _ => Err(er),
            })?;
            let mut cfg = config::Config::parse(&new)?;
            let restart = cfg.port != e.cfg.port;
            cfg.port = e.cfg.port;
            config::write_private(&file, new.as_bytes())?;
            e.cfg.replace(cfg);
            if key.starts_with("harness.") {
                e.probe_all().await;
            }
            e.poke();
            e.db.publish(json!({"type":"settings"}));
            Ok(json!({"ok":true,"restart":restart}))
        }
        "rules.show" => Ok(json!({"text":e.app_context()})),
        "rules.set" => {
            config::write_private(&e.paths.app_context(), args["text"].as_str().unwrap_or("").as_bytes())?;
            e.roles_changed();
            ok()
        }
        "backup.now" => {
            blocking(|| e.db.backup(&e.paths.backup()))?;
            Ok(json!({"path":e.paths.backup()}))
        }
        "doctor.run" => doctor(e).await,
        "files.list" => {
            let at = a.opt("path").map(|p| os::expand(p, &e.paths.home)).unwrap_or_else(|| e.paths.home.clone());
            slow(move || files(&at)).await
        }
        _ => bail!("không có chức năng {name}"),
    }
}

/// Folders to choose from; hidden ones only confuse.
fn files(at: &Path) -> Result<Value> {
    let at = os::real(at).with_context(|| format!("không tìm thấy {}", at.display()))?;
    let mut dirs: Vec<String> = std::fs::read_dir(&at)
        .with_context(|| format!("không mở được {}", at.display()))?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with(['.', '$']))
        .collect();
    dirs.sort_by_key(|d| d.to_lowercase());
    dirs.truncate(1000);
    Ok(json!({"path":at,"parent":at.parent(),"folders":dirs,"git":at.join(".git").exists(),"sep":std::path::MAIN_SEPARATOR.to_string()}))
}

/// Settings most people care about, in the order they matter.
const KNOWN: &[(&str, &str)] = &[
    ("max_agents", "Số người trong đội làm việc cùng lúc"),
    ("notify", "Báo trên màn hình khi cần bạn quyết định"),
    ("learn_roles", "Tự cải thiện vai trò sau những nhiệm vụ chưa trôi chảy"),
    ("quota_reserve_percent", "Ngừng giao việc mới cho một tài khoản khi đã dùng đến mức này (%)"),
    ("official_only", "Chỉ dùng chương trình AI chính chủ, chưa bị sửa đổi"),
    ("home_folder", "Thư mục cho dự án mới và việc không thuộc dự án nào"),
    ("allow_unsandboxed", "Cho đội làm việc cả khi máy không giới hạn được (kém an toàn)"),
    ("max_attempts", "Số lần thử lại khi một người gặp lỗi"),
    ("max_review_rounds", "Số vòng sửa trước khi hỏi trưởng nhóm"),
    ("max_extra_tasks", "Số việc trưởng nhóm được thêm mà không cần hỏi lại"),
    ("run_timeout_minutes", "Thời gian tối đa cho một lượt làm việc (phút)"),
    ("min_free_mb", "Ngừng giao việc khi ổ đĩa còn ít hơn (MB)"),
    ("marketplaces", "Các danh sách gói mở rộng và kỹ năng để tìm kiếm"),
    ("leader_harnesses", "AI cho trưởng nhóm, theo thứ tự ưu tiên"),
    ("enabled", "Đang dùng"),
    ("model", "Model mặc định"),
    ("max_parallel", "Số agent cùng lúc trên CLI này"),
    ("on_request", "Để dành: chỉ dùng khi việc được giao đích danh cho CLI này"),
    ("max_access", "Quyền cao nhất: read, verify hoặc write"),
];

fn settings(e: &Engine) -> Result<Value> {
    let flat = |c: &config::Config| -> Result<Vec<(String, Value)>> {
        fn walk(at: &str, v: Value, out: &mut Vec<(String, Value)>) {
            match v {
                Value::Object(o) if !o.is_empty() => {
                    o.into_iter().for_each(|(k, v)| walk(&if at.is_empty() { k } else { format!("{at}.{k}") }, v, out))
                }
                v => out.push((at.into(), v)),
            }
        }
        let mut out = vec![];
        walk("", serde_json::to_value(c)?, &mut out);
        Ok(out)
    };
    let defaults: std::collections::HashMap<String, Value> = flat(&config::Config::default())?.into_iter().collect();
    let mut list: Vec<Value> = flat(&e.cfg)?
        .into_iter()
        .map(|(k, v)| {
            let last = k.rsplit('.').next().unwrap_or(&k);
            let about = KNOWN.iter().find(|(n, _)| *n == last).map(|(_, a)| *a);
            json!({"key":k,"value":v,"default":defaults.get(&k),"about":about})
        })
        .collect();
    list.sort_by_key(|v| {
        let k = v["key"].as_str().unwrap_or("");
        let rank = KNOWN.iter().position(|(n, _)| Some(*n) == k.rsplit('.').next()).unwrap_or(99);
        (k.contains('.'), rank, k.to_string())
    });
    Ok(json!({"settings":list,"file":e.paths.config.join("config.toml"),"data":e.paths.data}))
}

async fn doctor(e: &Arc<Engine>) -> Result<Value> {
    let git = slow(|| Ok(std::process::Command::new("git").arg("--version").output()?)).await;
    let mut out = vec![];
    let mut line = |ok: bool, name: &str, text: String| out.push(json!({"ok":ok,"name":name,"text":text}));
    line(
        git.is_ok(),
        "Git",
        git.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_else(|_| "chưa cài; chạy `rolica setup`".into()),
    );
    line(e.strength.writes, "Giới hạn an toàn", sandbox::describe(e.strength).into());
    e.probe_all().await;
    let mut found = e.db.list::<HarnessState>("", "")?;
    found.sort_by(|a, b| a.name.cmp(&b.name));
    for h in found {
        let text = match h.status.as_str() {
            "login" => format!("{}: chưa đăng nhập, chạy `rolica login {}`", h.version, h.name),
            "disabled" => "đang tắt trong cài đặt".into(),
            "blocked" => h.detail.clone(),
            _ if !h.installed => format!("chưa cài, chạy `rolica setup install {}`", h.name),
            _ => format!("{} (quyền tối đa: {})", h.version, access_name(h.max_access)),
        };
        line(h.installed && !matches!(h.status.as_str(), "login" | "blocked"), &h.name, text);
    }
    let (roles, errors) = e.roles.all();
    line(errors.is_empty(), "Vai trò", if errors.is_empty() { format!("{} vai trò", roles.len()) } else { errors.join("; ") });
    let (items, bad) = blocking(|| e.roles.store.items());
    let missing: Vec<String> = items.iter().filter(|i| !i.missing.is_empty()).map(|i| format!("{} thiếu {}", i.name, i.missing.join(", "))).collect();
    let trouble: Vec<String> = bad.into_iter().chain(missing).collect();
    line(trouble.is_empty(), "Kho", if trouble.is_empty() { format!("{} mục", items.len()) } else { trouble.join("; ") });
    let hooks = e.hooks();
    line(hooks.is_ok(), "Hook", hooks.map(|h| format!("{} hook", h.len())).unwrap_or_else(|e| format!("{e:#}")));
    let free = os::free_mb(&e.paths.data).unwrap_or(0);
    line(free > e.cfg.min_free_mb, "Ổ đĩa", format!("còn {:.1} GB", free as f64 / 1024.0));
    Ok(json!({"lines":out,"config":e.paths.config,"data":e.paths.data}))
}

pub fn access_name(a: Access) -> &'static str {
    match a {
        Access::Read => "chỉ xem",
        Access::Verify => "chạy thử trong bản sao",
        Access::Write => "được sửa",
    }
}

/// How many missions the page gets at a time, besides the open ones.
const PAGE: usize = 30;

/// Split off the newest missions before the one called `before`. The second value is where the next page starts.
pub fn page_of(mut all: Vec<Mission>, before: Option<&str>) -> (Vec<Mission>, Option<String>) {
    let end = before.and_then(|b| all.iter().position(|m| m.id == b)).unwrap_or(all.len());
    let start = end.saturating_sub(PAGE);
    let next = (start > 0).then(|| all[start].id.clone());
    let mut n = 0;
    all.retain(|m| {
        n += 1;
        (start < n && n <= end) || (before.is_none() && m.status.is_open())
    });
    (all, next)
}

pub fn work_of(e: &Engine, missions: &[Mission]) -> Result<(Vec<Task>, Vec<Run>)> {
    let (mut tasks, mut runs) = (vec![], vec![]);
    for m in missions {
        tasks.extend(e.db.list::<Task>(&m.project, &m.id)?);
        runs.extend(e.db.list::<Run>(&m.project, &m.id)?);
    }
    Ok((tasks, runs))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever the terminal can do, the page can do as well, and the other way round.
    #[test]
    fn the_page_and_the_terminal_can_do_the_same() {
        // These only read what the page already holds, because it follows every change.
        let held = ["chat.read", "cli.list", "mission.list", "mission.show", "project.list", "proposal.list", "question.list", "role.show"];
        let name = regex::Regex::new(r"'([a-z]+\.[a-z_]+)'").unwrap();
        let mut used = std::collections::BTreeSet::new();
        for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/ui/src")).unwrap().flatten() {
            let text = std::fs::read_to_string(f.path()).unwrap();
            for c in name.captures_iter(&text) {
                assert!(ACTIONS.iter().any(|a| a.name == &c[1]) || EVENTS.iter().any(|e| e.0 == &c[1]), "{:?} asks for {}", f.path(), &c[1]);
                used.insert(c[1].to_string());
            }
        }
        for a in ACTIONS {
            assert!(used.contains(a.name) != held.contains(&a.name), "{} belongs in the page, or in `held`", a.name);
        }
    }

    #[test]
    fn every_action_is_well_formed() {
        let mut names = std::collections::HashSet::new();
        for a in ACTIONS {
            assert!(names.insert(a.name), "{} is there twice", a.name);
            assert!(a.name.split_once('.').is_some_and(|(n, v)| !n.is_empty() && !v.is_empty() && !v.contains('.')), "{}", a.name);
            // The terminal takes needed ones by position, so they have to come first.
            let first_free = a.args.iter().position(|x| !x.need).unwrap_or(a.args.len());
            assert!(a.args[first_free..].iter().all(|x| !x.need), "{}: needed arguments come first", a.name);
        }
        // Each is answered below, and nothing is answered that is not listed.
        let code = include_str!("actions.rs");
        let body = &code[code.find("pub async fn run(").unwrap()..code.find("/// Folders to choose from").unwrap()];
        for a in ACTIONS {
            assert!(body.contains(&format!("\"{}\"", a.name)), "{} does nothing", a.name);
        }
    }

    #[test]
    fn old_missions_come_in_pages_and_open_ones_always() {
        let all: Vec<Mission> = (0..PAGE * 2 + 5)
            .map(|i| {
                serde_json::from_value(json!({
                    "id":format!("m{i}"),"project":"p","title":"","goal":"","parts":[],
                    "status":if i == 2 { "running" } else { "merged" },"created":now(),"updated":now(),
                }))
                .unwrap()
            })
            .collect();
        let ids = |m: &[Mission]| m.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let (first, next) = page_of(all.clone(), None);
        assert_eq!((first.len(), first[0].id.as_str(), next.as_deref()), (PAGE + 1, "m2", Some("m35")));
        let (second, next) = page_of(all.clone(), next.as_deref());
        assert_eq!((ids(&second)[0].as_str(), ids(&second)[PAGE - 1].as_str(), next.as_deref()), ("m5", "m34", Some("m5")));
        let (last, next) = page_of(all, next.as_deref());
        assert_eq!((ids(&last), next), (vec!["m0".into(), "m1".into(), "m2".into(), "m3".into(), "m4".into()], None));
    }
}
