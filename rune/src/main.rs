//! Secria Mail — native Rune desktop client for the zero-access Secria mail service.
//!
//! The UI is plain Rune views in OpenCode's light visual language; mail logic lives in the
//! local sidecar (`../server.ts`), which talks to Secria's REST API and decrypts messages
//! on this machine. This app starts that sidecar if needed, then drives it over localhost.
//!
//! `cargo run` opens the window; `-- --snap out.png [--scene name]` renders headless.
//! Shortcuts: c = compose, r = refresh, j/k or arrows = move selection, Esc = close dialog.

#![forbid(unsafe_code)]

use std::process::{Command, Stdio};

use rune::tok::type_;
use rune::{
    App, AppHandle, AppSpec, Color, Cx, El, KeyEvent, Key, ScrollSpec, TextEdit, TextStyle, Tx,
    col, el, row, text, text_input,
};

// OpenCode light theme (packages/desktop/apps/desktop/assets/theme.json, `light` section).
// Rune colors are linear-light; these are the sRGB hexes converted to linear.
const BG: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }; // grey-50 #ffffff
const DEEP: Color = Color { r: 0.95597, g: 0.95597, b: 0.95597, a: 1.0 }; // grey-100 #fafafa
const LAYER: Color = Color { r: 0.88792, g: 0.88792, b: 0.88792, a: 1.0 }; // grey-200 #f2f2f2
const TEXT: Color = Color { r: 0.00802, g: 0.00802, b: 0.00802, a: 1.0 }; // grey-1100 #161616
const MUTED: Color = Color { r: 0.10702, g: 0.10702, b: 0.10702, a: 1.0 }; // grey-700 #5c5c5c
const FAINT: Color = Color { r: 0.21586, g: 0.21586, b: 0.21586, a: 1.0 }; // grey-600 #808080
const ACCENT: Color = Color { r: 0.04374, g: 0.10702, b: 0.92158, a: 1.0 }; // blue-600 #3b5cf6
const ACCENT_TINT: Color = Color { r: 0.04374, g: 0.10702, b: 0.92158, a: 0.10 };
const ON_ACCENT: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
const BORDER: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.10 }; // alpha-dark-10
const HOVER: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.05 };
const SCRIM: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.5 };
const ERR: Color = Color { r: 0.69385, g: 0.02738, b: 0.0452, a: 1.0 }; // red #d92e3c
const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

const FOLDERS: [&str; 7] = ["inbox", "sent", "drafts", "archive", "trash", "starred", "all"];

const F_BRAND: TextStyle = TextStyle::new(15.0, 700.0);
const F_SUBJECT: TextStyle = TextStyle::new(13.0, 600.0);
const F_BODY: TextStyle = TextStyle::new(13.0, 400.0);
const F_META: TextStyle = TextStyle::new(11.5, 400.0);
const F_SMALL: TextStyle = TextStyle::new(11.0, 500.0);
const F_SECTION: TextStyle = TextStyle::new(10.5, 700.0).tracking(0.8);
const F_TITLE: TextStyle = TextStyle::new(17.0, 700.0);

#[derive(Clone, Default)]
struct Msg {
    message_id: String,
    from: String,
    subject: String,
    date: String,
    body: String,
    unread: bool,
}

struct State {
    handle: Option<AppHandle<State>>,
    accounts: Vec<String>,
    active: String,
    folder: String,
    messages: Vec<Msg>,
    thread: Vec<Msg>,
    selected: Option<usize>,
    search: TextEdit,
    new_email: TextEdit,
    new_pass: TextEdit,
    c_to: TextEdit,
    c_subject: TextEdit,
    c_body: TextEdit,
    show_add: bool,
    show_compose: bool,
    status: String,
    err: bool,
}

fn base_url() -> String {
    std::env::var("SECRIA_MAIL_URL").unwrap_or_else(|_| "http://127.0.0.1:8790".into())
}

fn http(method: &str, path: &str, body: Option<&serde_json::Value>) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(1))
        .timeout(std::time::Duration::from_secs(20))
        .build();
    let url = format!("{}{}", base_url(), path);
    let req = if method == "POST" { agent.post(&url) } else { agent.get(&url) };
    let res = match body {
        Some(v) => {
            let s = v.to_string();
            req.send_string(&s)
        }
        None => req.call(),
    };
    res.map_err(|e| e.to_string())
        .and_then(|r| r.into_string().map_err(|e| e.to_string()))
}

fn parse_msgs(raw: &str) -> Vec<Msg> {
    serde_json::from_str::<serde_json::Value>(raw)
        .map(|v| {
            v.as_array().map(|arr| {
                arr.iter().map(|m| Msg {
                    message_id: m.get("messageId").and_then(|x| x.as_str()).unwrap_or("").into(),
                    from: m.get("from").and_then(|x| x.as_str()).unwrap_or("").into(),
                    subject: m.get("subject").and_then(|x| x.as_str()).unwrap_or("").into(),
                    date: m.get("date").and_then(|x| x.as_str()).unwrap_or("").into(),
                    body: m.get("body").and_then(|x| x.as_str()).unwrap_or("").into(),
                    unread: m.get("unread").and_then(|x| x.as_bool()).unwrap_or(false),
                }).collect()
            }).unwrap_or_default()
        })
        .unwrap_or_default()
}

fn parse_accounts(raw: &str) -> Vec<String> {
    serde_json::from_str::<serde_json::Value>(raw)
        .map(|v| {
            v.as_array().map(|a| {
                a.iter().filter_map(|x| x.get("email").and_then(|e| e.as_str()).map(String::from)).collect()
            }).unwrap_or_default()
        })
        .unwrap_or_default()
}

fn load_messages(handle: &AppHandle<State>, email: String, folder: String, query: Option<String>) {
    let h = handle.clone();
    std::thread::spawn(move || {
        let mut path = format!("/api/mail/{email}/messages?folder={folder}");
        if let Some(q) = &query {
            path.push_str(&format!("&query={q}"));
        }
        let res = http("GET", &path, None);
        h.update(move |s: &mut State, _: &mut Tx| {
            match res {
                Ok(raw) => {
                    s.messages = parse_msgs(&raw);
                    s.thread = Vec::new();
                    s.selected = None;
                    s.err = false;
                    s.status = format!("{} message(s) in {folder}", s.messages.len());
                }
                Err(e) => { s.err = true; s.status = e; }
            }
        });
    });
}

fn refresh_current(s: &mut State) {
    if s.active.is_empty() { return }
    let h = s.handle.clone().unwrap();
    s.status = "loading…".into();
    s.err = false;
    load_messages(&h, s.active.clone(), s.folder.clone(), None);
}

fn select_index(s: &mut State, i: usize) {
    let Some(m) = s.messages.get(i).cloned() else { return };
    s.selected = Some(i);
    let mid = m.message_id.clone();
    let email = s.active.clone();
    s.thread = vec![m];
    let h = s.handle.clone().unwrap();
    std::thread::spawn(move || {
        let res = http("GET", &format!("/api/mail/{email}/thread?messageId={mid}"), None);
        h.update(move |s: &mut State, _: &mut Tx| {
            if let Ok(raw) = res { s.thread = parse_msgs(&raw); }
        });
    });
}

fn move_selection(s: &mut State, delta: i64) -> bool {
    if s.messages.is_empty() { return false }
    let next = match s.selected {
        Some(i) => (i as i64 + delta).clamp(0, s.messages.len() as i64 - 1) as usize,
        None => if delta > 0 { 0 } else { s.messages.len() - 1 },
    };
    select_index(s, next);
    true
}

/// Bring the sidecar up if needed, load accounts, and open the first mailbox.
fn boot(handle: &AppHandle<State>) {
    let h = handle.clone();
    std::thread::spawn(move || {
        let server = std::env::var("SECRIA_MAIL_SERVER").unwrap_or_else(|_| {
            format!("{}/Apps/secria-mail/server.ts", std::env::var("HOME").unwrap_or_default())
        });
        let up = || http("GET", "/api/health", None).is_ok();
        if !up() {
            let _ = Command::new("node").arg(server)
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .spawn();
            for _ in 0..60 {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if up() { break }
            }
        }
        let accounts = parse_accounts(&http("GET", "/api/accounts", None).unwrap_or_default());
        let first = accounts.first().cloned();
        let h2 = h.clone();
        h.update(move |s: &mut State, _: &mut Tx| {
            s.accounts = accounts;
            if let Some(email) = first {
                s.active = email.clone();
                s.status = format!("signed in as {email}");
                load_messages(&h2, email, s.folder.clone(), None);
            } else {
                s.status = "no accounts — add one to start".into();
            }
        });
    });
}

fn on_key(s: &mut State, ev: &KeyEvent, _: &mut Tx) -> bool {
    match &ev.key {
        Key::Escape => {
            if s.show_add || s.show_compose {
                s.show_add = false;
                s.show_compose = false;
                true
            } else { false }
        }
        Key::Text(t) if t.eq_ignore_ascii_case("c") => {
            if !s.show_add && !s.show_compose && !s.accounts.is_empty() { s.show_compose = true; true } else { false }
        }
        Key::Text(t) if t.eq_ignore_ascii_case("r") => {
            if !s.show_add && !s.show_compose { refresh_current(s); true } else { false }
        }
        Key::Text(t) if t.eq_ignore_ascii_case("j") => move_selection(s, 1),
        Key::Text(t) if t.eq_ignore_ascii_case("k") => move_selection(s, -1),
        Key::Down => move_selection(s, 1),
        Key::Up => move_selection(s, -1),
        _ => false,
    }
}

fn short_date(d: &str) -> String {
    // "2026-12-20T11:03:00Z" -> "Dec 20 11:03"; anything else passes through trimmed.
    let s = d.trim();
    if s.len() < 16 || !s.starts_with("20") {
        return s.chars().take(16).collect();
    }
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mm = s.get(5..7).and_then(|x| x.parse::<usize>().ok()).unwrap_or(0).clamp(1, 12);
    format!("{} {} {}", months[mm - 1], &s[8..10], s.get(11..16).unwrap_or(""))
}

fn initials(name: &str) -> String {
    let c = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?');
    c.to_uppercase().collect()
}

fn avatar(name: &str, size: f32) -> El {
    el().size(size, size).radius(size / 2.0).fill(ACCENT_TINT).center()
        .child(text(initials(name)).font(F_SMALL).color(ACCENT))
}

fn button(key: &str, label: &str, primary: bool, on_press: impl Fn(&mut State, &mut Tx) + Send + Sync + 'static) -> El {
    let mut b = el().key(key).role("button").label(label).h(34.0).px(14.0).center().radius(8.0);
    b = if primary {
        b.fill(ACCENT).hover(ACCENT.alpha(0.85))
            .child(text(label.to_string()).font(F_SUBJECT).color(ON_ACCENT))
    } else {
        b.fill(TRANSPARENT).hover(HOVER)
            .child(text(label.to_string()).font(F_SUBJECT).color(MUTED))
    };
    b.on_press(move |s: &mut State, tx: &mut Tx| on_press(s, tx))
}

fn section_label(label: &str) -> El {
    text(label.to_uppercase()).font(F_SECTION).color(FAINT).px(14.0).pt(14.0).pb(4.0)
}

fn input(field: &TextEdit, key: &str, label: &str, placeholder: &str, h: f32) -> El {
    text_input(field, type_::BODY).key(key).label(label).placeholder(placeholder, FAINT)
        .color(TEXT).w_full().h(h).px(10.0).radius(8.0).fill(LAYER)
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let handle = s.handle.clone().expect("handle set before first frame");

    // ---------------------------------------------------------------- sidebar
    let mut sidebar = col().key("sidebar").w(240.0).h_full().fill(DEEP);

    // brand
    sidebar = sidebar.child(
        row().key("brand").w_full().items_center().gap(9.0).px(14.0).pt(14.0).pb(6.0)
            .child(el().size(26.0, 26.0).radius(7.0).fill(ACCENT).center()
                .child(text("S").font(F_BRAND).color(ON_ACCENT)))
            .child(text("Secria Mail").font(F_BRAND).color(TEXT)));

    // accounts
    sidebar = sidebar.child(section_label("accounts"));
    if s.accounts.is_empty() {
        sidebar = sidebar.child(
            text("No accounts yet").font(F_META).color(FAINT).px(14.0).py(4.0));
    }
    for a in &s.accounts {
        let active = *a == s.active;
        let ae = a.clone();
        let h = handle.clone();
        sidebar = sidebar.child(
            row().key(format!("acct/{a}")).role("button").label(a.clone()).w_full().items_center().gap(8.0)
                .px(10.0).py(6.0).radius(8.0).hover(HOVER)
                .fill(if active { LAYER } else { TRANSPARENT })
                .child(el().w(3.0).h(16.0).radius(2.0)
                    .fill(if active { ACCENT } else { TRANSPARENT }))
                .child(avatar(a, 22.0))
                .child(text(a.clone()).font(F_SMALL).color(if active { TEXT } else { MUTED }).shrink().truncate())
                .on_press(move |st: &mut State, _: &mut Tx| {
                    st.active = ae.clone();
                    st.status = "loading…".into();
                    st.err = false;
                    let email = ae.clone();
                    let folder = st.folder.clone();
                    load_messages(&h, email, folder, None);
                }));
    }

    let h_add = handle.clone();
    sidebar = sidebar.child(
        el().key("add-account").role("button").label("Add account").px(14.0).py(7.0).radius(8.0).hover(HOVER)
            .child(text("+ Add account".to_string()).font(F_SMALL).color(ACCENT))
            .on_press(move |st: &mut State, _: &mut Tx| { st.show_add = true; let _ = &h_add; }));

    // folders
    sidebar = sidebar.child(section_label("folders"));
    for f in FOLDERS {
        let active = f == s.folder;
        let fh = handle.clone();
        let folder = f.to_string();
        sidebar = sidebar.child(
            el().key(format!("folder/{f}")).role("button").label(f.to_string()).w_full().px(10.0).py(6.0)
                .radius(8.0).hover(HOVER)
                .fill(if active { LAYER } else { TRANSPARENT })
                .child(text(f.to_string()).font(F_SMALL).color(if active { TEXT } else { MUTED }))
                .on_press(move |st: &mut State, _: &mut Tx| {
                    st.folder = folder.clone();
                    st.status = "loading…".into();
                    st.err = false;
                    let email = st.active.clone();
                    load_messages(&fh, email, folder.clone(), None);
                }));
    }

    // spacer + footer
    sidebar = sidebar
        .child(col().grow(1.0).min_h(0.0))
        .child(text(if s.accounts.is_empty() { "local · v0.1" } else { "local · v0.1" })
            .font(F_META).color(FAINT).px(14.0).py(10.0));

    // ---------------------------------------------------------------- list pane
    let search = input(&s.search, "search", "Search mail", "Search mail…  (press Enter)", 36.0)
        .on_edit(|st: &mut State| &mut st.search)
        .on_submit(|st: &mut State, _: &mut Tx| {
            let q = st.search.text.trim().to_string();
            let h = st.handle.clone().unwrap();
            let email = st.active.clone();
            let folder = st.folder.clone();
            st.status = "loading…".into();
            st.err = false;
            load_messages(&h, email, folder, if q.is_empty() { None } else { Some(q) });
        });
    let compose_btn = button("compose", "New", true, |st: &mut State, _: &mut Tx| { st.show_compose = true; });

    let unread = s.messages.iter().filter(|m| m.unread).count();
    let status_text = if s.err {
        s.status.clone()
    } else if s.messages.is_empty() {
        s.status.clone()
    } else {
        format!("{} · {} unread", s.status, unread)
    };

    let mut rows = col().key("rows").w_full().grow(1.0).shrink().min_h(0.0).px(6.0)
        .scroll(ScrollSpec { stick_bottom: false });
    if s.messages.is_empty() && !s.status.is_empty() && !s.err {
        rows = rows.child(col().w_full().grow(1.0).center()
            .child(text("No messages here").font(F_SUBJECT).color(FAINT)));
    }
    for (i, m) in s.messages.iter().enumerate() {
        let sel = s.selected == Some(i);
        let mi = i;
        let from = m.from.clone();
        let subj = m.subject.clone();
        let date = short_date(&m.date);
        let snip = m.body.chars().take(100).collect::<String>().replace('\n', " ");
        rows = rows.child(
            el().key(format!("msg/{i}")).role("button").label(if subj.is_empty() { from.clone() } else { subj.clone() })
                .w_full().px(12.0).py(9.0).radius(10.0).hover(HOVER)
                .fill(if sel { LAYER } else { TRANSPARENT })
                .border(if sel { 1.0 } else { 0.0 }, if sel { BORDER } else { TRANSPARENT })
                .child(col().w_full().gap(2.0)
                    .child(row().w_full().gap(6.0).items_center()
                        .child(el().size(6.0, 6.0).radius(3.0)
                            .fill(if m.unread { ACCENT } else { TRANSPARENT }))
                        .child(text(from).font(if m.unread { F_SUBJECT } else { F_SMALL })
                            .color(if m.unread { TEXT } else { MUTED }).shrink().truncate())
                        .child(text(date).font(F_META).color(FAINT)))
                    .child(text(subj).font(F_SUBJECT).color(if m.unread { TEXT } else { MUTED }).shrink().truncate())
                    .child(text(snip).font(F_META).color(FAINT).shrink().truncate()))
                .on_press(move |st: &mut State, _: &mut Tx| { select_index(st, mi); }));
    }

    let list = col().key("list").w(380.0).h_full().fill(BG)
        .child(row().w_full().gap(8.0).px(12.0).pt(12.0).pb(8.0).items_center()
            .child(search.grow(1.0))
            .child(compose_btn))
        .child(text(status_text).font(F_META).color(if s.err { ERR } else { FAINT }).px(14.0).pb(6.0))
        .child(rows);

    // ---------------------------------------------------------------- reader
    let mut reader = col().key("reader").grow(1.0).shrink().min_h(0.0).h_full().fill(DEEP);
    if let Some(last) = s.thread.last() {
        let mut page = col().key("thread").w_full().grow(1.0).shrink().min_h(0.0)
            .px(20.0).py(16.0).gap(12.0)
            .scroll(ScrollSpec { stick_bottom: false });
        for (i, m) in s.thread.iter().enumerate() {
            page = page.child(
                el().key(format!("tmsg/{i}")).w_full().radius(12.0).fill(BG).border(1.0, BORDER)
                    .px(16.0).py(14.0)
                    .child(col().w_full().gap(8.0)
                        .child(row().w_full().gap(10.0).items_center()
                            .child(avatar(&m.from, 30.0))
                            .child(col().gap(1.0)
                                .child(text(m.from.clone()).font(F_SUBJECT).color(TEXT).shrink().truncate())
                                .child(text(short_date(&m.date)).font(F_META).color(FAINT))))
                        .child(text(m.body.clone()).font(F_BODY).color(TEXT).wrap().w_full())));
        }
        reader = reader
            .child(col().key("thead").w_full().px(20.0).pt(16.0).pb(10.0)
                .child(text(if last.subject.is_empty() { "(no subject)".to_string() } else { last.subject.clone() })
                    .font(F_TITLE).color(TEXT).wrap()))
            .child(page);
    } else {
        reader = reader.child(col().w_full().grow(1.0).center()
            .child(col().items_center().gap(6.0)
                .child(text("Select a message").font(F_SUBJECT).color(FAINT))
                .child(text("or press j / k to browse").font(F_META).color(FAINT))));
    }

    // ---------------------------------------------------------------- root
    let divider = |n: u32| el().key(format!("divider/{n}")).w(1.0).h_full().fill(BORDER);
    let mut root = row().w_full().h_full().fill(BG)
        .child(sidebar).child(divider(0)).child(list).child(divider(1)).child(reader);

    if s.show_add {
        let email_e = input(&s.new_email, "new-email", "Email", "you@secria.me", 40.0)
            .on_edit(|st: &mut State| &mut st.new_email);
        let pass_e = input(&s.new_pass, "new-pass", "Password", "password", 40.0)
            .on_edit(|st: &mut State| &mut st.new_pass);
        let save = button("add-save", "Sign in", true, |st: &mut State, _: &mut Tx| {
            st.show_add = false;
            let email = st.new_email.text.trim().to_string();
            let pass = st.new_pass.text.clone();
            let h = st.handle.clone().unwrap();
            st.new_email.text = String::new();
            st.new_pass.text = String::new();
            std::thread::spawn(move || {
                let body = serde_json::json!({ "email": email, "password": pass });
                let res = http("POST", "/api/accounts", Some(&body));
                let h2 = h.clone();
                h.update(move |s: &mut State, _: &mut Tx| {
                    match res {
                        Ok(raw) => {
                            let new_email = serde_json::from_str::<serde_json::Value>(&raw)
                                .ok()
                                .and_then(|v| v.get("email").and_then(|e| e.as_str()).map(String::from));
                            match new_email {
                                Some(e) => {
                                    s.accounts.retain(|x| x != &e);
                                    s.accounts.push(e.clone());
                                    s.active = e.clone();
                                    s.err = false;
                                    s.status = format!("signed in as {e}");
                                    load_messages(&h2, e, s.folder.clone(), None);
                                }
                                None => { s.err = true; s.status = "sign-in failed".into(); }
                            }
                        }
                        Err(e) => { s.err = true; s.status = e; }
                    }
                });
            });
        });
        let cancel = button("add-cancel", "Cancel", false, |st: &mut State, _: &mut Tx| { st.show_add = false; });
        root = root.child(
            el().key("add-overlay").absolute(0.0, 0.0).w_full().h_full().fill(SCRIM).center()
                .child(col().key("add-card").w(430.0).radius(14.0).fill(BG).border(1.0, BORDER)
                    .padding(20.0).gap(10.0)
                    .child(text("Add Secria account").font(F_TITLE).color(TEXT))
                    .child(text("Keys are derived on this machine; credentials stay local.")
                        .font(F_META).color(MUTED))
                    .child(email_e).child(pass_e)
                    .child(row().w_full().gap(8.0).justify_center().pt(4.0).child(save).child(cancel))));
    }

    if s.show_compose {
        let to_e = input(&s.c_to, "c-to", "To", "recipient@example.com", 38.0)
            .on_edit(|st: &mut State| &mut st.c_to);
        let sub_e = input(&s.c_subject, "c-sub", "Subject", "subject", 38.0)
            .on_edit(|st: &mut State| &mut st.c_subject);
        let body_e = text_input(&s.c_body, type_::BODY).key("c-body").label("Message body")
            .placeholder("message", FAINT)
            .color(TEXT).w_full().h(240.0).px(10.0).py(8.0).radius(8.0).fill(LAYER)
            .return_inserts_newline(true)
            .on_edit(|st: &mut State| &mut st.c_body);
        let send = button("send", "Send", true, |st: &mut State, _: &mut Tx| {
            st.show_compose = false;
            let to = st.c_to.text.trim().to_string();
            let subject = st.c_subject.text.clone();
            let body = st.c_body.text.clone();
            let email = st.active.clone();
            st.c_to.text = String::new();
            st.c_subject.text = String::new();
            st.c_body.text = String::new();
            let h = st.handle.clone().unwrap();
            std::thread::spawn(move || {
                let recips: Vec<String> = to.split(',').map(|x| x.trim().to_string())
                    .filter(|x| !x.is_empty()).collect();
                let req_body = serde_json::json!({ "to": recips, "subject": subject, "body": body });
                let res = http("POST", &format!("/api/mail/{email}/send"), Some(&req_body));
                h.update(move |s: &mut State, _: &mut Tx| {
                    match res {
                        Ok(_) => { s.err = false; s.status = "message sent".into(); }
                        Err(e) => { s.err = true; s.status = e; }
                    }
                });
            });
        });
        let cancel = button("compose-cancel", "Cancel", false, |st: &mut State, _: &mut Tx| { st.show_compose = false; });
        root = root.child(
            el().key("compose-overlay").absolute(0.0, 0.0).w_full().h_full().fill(SCRIM).center()
                .child(col().key("compose-card").w(560.0).radius(14.0).fill(BG).border(1.0, BORDER)
                    .padding(20.0).gap(8.0)
                    .child(text("New message").font(F_TITLE).color(TEXT))
                    .child(to_e).child(sub_e).child(body_e)
                    .child(row().w_full().gap(8.0).justify_center().pt(4.0).child(send).child(cancel))));
    }
    root
}

fn main() {
    let spec = AppSpec::<State> {
        on_key: Some(on_key),
        ..AppSpec::new("Secria Mail", (1240.0, 800.0), State::blank, view)
    };
    let app = App::new(spec);
    let handle = app.handle();
    let init_handle = handle.clone();
    app.init(move || {
        let mut s = State::blank();
        s.handle = Some(init_handle.clone());
        // Best-effort synchronous first load (localhost, milliseconds) so the very
        // first frame already shows mail instead of flashing an empty state. If the
        // sidecar is not up yet this fails fast and boot() takes over asynchronously.
        let accounts = parse_accounts(&http("GET", "/api/accounts", None).unwrap_or_default());
        if let Some(first) = accounts.first().cloned() {
            s.accounts = accounts;
            s.active = first.clone();
            let raw = http("GET", &format!("/api/mail/{first}/messages?folder={}", s.folder), None)
                .unwrap_or_default();
            s.messages = parse_msgs(&raw);
            s.status = format!("{} message(s) in {}", s.messages.len(), s.folder);
        }
        s
    })
        .on_ready(move |_| {
            let h = handle.clone();
            handle.update(move |s: &mut State, _: &mut Tx| {
                if s.accounts.is_empty() {
                    boot(&h);
                }
            });
        })
        .run();
}

impl State {
    fn blank() -> State {
        State {
            handle: None,
            accounts: Vec::new(),
            active: String::new(),
            folder: "inbox".into(),
            messages: Vec::new(),
            thread: Vec::new(),
            selected: None,
            search: TextEdit::new(""),
            new_email: TextEdit::new(""),
            new_pass: TextEdit::new(""),
            c_to: TextEdit::new(""),
            c_subject: TextEdit::new(""),
            c_body: TextEdit::new(""),
            show_add: false,
            show_compose: false,
            status: String::new(),
            err: false,
        }
    }
}