//! Quyết định mục nào được phép điền vào trang nào. Kiểm tra ở đây chứ không tin tiện ích.

use std::net::IpAddr;

use url::{Host, Url};

use crate::{
    model::{Document, EntryData, Kind},
    Result,
};

/// Nơi đang cần điền.
#[derive(Clone, Debug)]
pub enum Page {
    Web(Url),
    /// Ứng dụng Android: `android://<sha256 chứng chỉ ký>@<tên gói>` và tên hiển thị.
    /// Có chứng chỉ nên ứng dụng giả trùng tên gói không khớp.
    App {
        link: String,
        name: String,
    },
}

impl Page {
    pub fn web(url: &str) -> Option<Page> {
        Url::parse(url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https"))
            .map(Page::Web)
    }

    pub fn app(link: &str, name: &str) -> Option<Page> {
        let (hash, package) = link.strip_prefix(APP_SCHEME)?.split_once('@')?;
        let ok = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        };
        (ok(hash) && ok(package)).then(|| Page::App {
            link: link.to_owned(),
            name: if name.trim().is_empty() {
                package
            } else {
                name.trim()
            }
            .to_owned(),
        })
    }
}

const APP_SCHEME: &str = "android://";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Match {
    /// Cùng tên miền gốc, ví dụ lưu `accounts.google.com` và đang ở `mail.google.com`.
    Related,
    /// Đúng máy chủ đã lưu.
    Exact,
}

fn is_local(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.parse::<IpAddr>().is_ok()
}

fn host_of(url: &Url) -> Option<String> {
    Some(match url.host()? {
        Host::Domain(d) => d.trim_end_matches('.').to_lowercase(),
        Host::Ipv4(ip) => ip.to_string(),
        Host::Ipv6(ip) => ip.to_string(),
    })
}

/// Tên miền đăng ký được, theo Public Suffix List: `a.github.io` và `b.github.io` là hai chủ khác nhau.
fn base_domain(host: &str) -> Option<&str> {
    let domain = psl::domain(host.as_bytes())?;
    if !domain.suffix().is_known() {
        return None;
    }
    std::str::from_utf8(domain.as_bytes()).ok()
}

fn compare(saved: &str, page: &Url) -> Option<Match> {
    let has_scheme = saved.contains("://");
    let saved = Url::parse(&if has_scheme {
        saved.to_owned()
    } else {
        format!("https://{saved}")
    })
    .ok()?;
    if !matches!(saved.scheme(), "http" | "https") {
        return None;
    }
    let (saved_host, page_host) = (host_of(&saved)?, host_of(page)?);
    let local = is_local(&page_host);
    // Không điền mật khẩu của trang https vào bản http của nó. Ghi địa chỉ nội bộ
    // mà không có http:// thì chấp nhận cả hai.
    match page.scheme() {
        "https" => {}
        "http" if saved.scheme() == "http" || (local && !has_scheme) => {}
        _ => return None,
    }
    if saved_host == page_host {
        let port_ok = saved
            .port()
            .is_none_or(|p| Some(p) == page.port_or_known_default());
        // Trên máy nội bộ, mỗi cổng thường là một ứng dụng khác.
        let same_app =
            !local || saved.port_or_known_default() == page.port_or_known_default() || !has_scheme;
        return (port_ok && same_app).then_some(Match::Exact);
    }
    if local {
        return None;
    }
    let base = base_domain(&page_host)?;
    (base_domain(&saved_host)? == base).then_some(Match::Related)
}

/// Trường URL của một mục có thể chứa nhiều địa chỉ, cách nhau bằng dấu phẩy hoặc khoảng trắng.
fn addresses(url: &str) -> impl Iterator<Item = &str> {
    url.split([',', ' ', '\n']).filter(|s| !s.is_empty())
}

pub fn matches(data: &EntryData, page: &Page) -> Option<Match> {
    match page {
        Page::Web(page) => addresses(&data.url)
            .filter_map(|saved| compare(saved, page))
            .max(),
        Page::App { link, .. } => addresses(&data.url)
            .any(|saved| saved == link)
            .then_some(Match::Exact),
    }
}

/// Ghi nhớ ứng dụng này cho mục, sau khi người dùng tự chọn mục để điền vào nó.
pub fn link(data: &mut EntryData, page: &Page) {
    if let (Page::App { link, .. }, None) = (page, matches(data, page)) {
        if !data.url.trim().is_empty() {
            data.url.push_str(", ");
        }
        data.url.push_str(link);
    }
}

/// Các mục dùng được cho trang, khớp chính xác đứng trước, mới sửa đứng trước.
pub fn find<'a>(doc: &'a Document, page: &Page) -> Vec<(&'a str, &'a EntryData, Match)> {
    let mut found: Vec<_> = doc
        .entries
        .iter()
        .filter_map(|(id, entry)| {
            let now = entry.current().filter(|r| !r.trashed)?;
            if now.data.username.is_empty() && now.data.password.is_empty() {
                return None;
            }
            Some((
                id.as_str(),
                &now.data,
                matches(&now.data, page)?,
                now.stamp.at,
            ))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse((f.2, f.3)));
    found
        .into_iter()
        .map(|(id, data, m, _)| (id, data, m))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Capture {
    /// Đã lưu y hệt.
    Known,
    /// Cùng tài khoản nhưng mật khẩu khác.
    Update(String),
    New,
}

/// So tài khoản vừa đăng nhập trên web với kho.
pub fn classify(doc: &Document, page: &Page, username: &str, password: &str) -> Capture {
    let mut update = None;
    for (id, data, _) in find(doc, page) {
        let same_user = data.username.eq_ignore_ascii_case(username);
        // Trang đổi mật khẩu hay bước hai thường không có ô tên đăng nhập.
        if (same_user || username.is_empty()) && data.password == password {
            return Capture::Known;
        }
        if same_user && update.is_none() {
            update = Some(id.to_owned());
        }
    }
    update.map_or(Capture::New, Capture::Update)
}

pub fn new_entry(page: &Page, username: &str, password: &str) -> EntryData {
    let (title, url) = match page {
        Page::Web(page) => {
            let host = host_of(page).unwrap_or_default();
            let title = host.strip_prefix("www.").unwrap_or(&host).to_owned();
            (title, page.origin().ascii_serialization())
        }
        Page::App { link, name } => (name.clone(), link.clone()),
    };
    EntryData {
        kind: Kind::Login,
        title,
        username: username.to_owned(),
        password: password.to_owned(),
        url,
        ..Default::default()
    }
}

/// Lưu tài khoản vừa dùng: cập nhật mục cũ nếu cùng tài khoản, không thì tạo mục mới.
pub fn store(
    doc: &mut Document,
    device: &str,
    page: &Page,
    username: &str,
    password: &str,
) -> Result<()> {
    match classify(doc, page, username, password) {
        Capture::Known => Ok(()),
        Capture::Update(id) => {
            let mut data = doc.live(&id)?.data.clone();
            data.password = password.to_owned();
            doc.save(device, Some(&id), data).map(|_| ())
        }
        Capture::New => doc
            .save(device, None, new_entry(page, username, password))
            .map(|_| ()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(saved: &str, page: &str) -> Option<Match> {
        matches(
            &EntryData {
                url: saved.into(),
                ..Default::default()
            },
            &Page::web(page).unwrap(),
        )
    }

    #[test]
    fn url_rules() {
        use Match::*;
        for (saved, page, want) in [
            (
                "https://github.com/login",
                "https://github.com/session",
                Some(Exact),
            ),
            ("github.com", "https://GitHub.com/", Some(Exact)),
            (
                "accounts.google.com",
                "https://mail.google.com",
                Some(Related),
            ),
            ("shop.com.vn", "https://khac.com.vn", None),
            ("a.github.io", "https://b.github.io", None),
            ("a.vercel.app", "https://b.vercel.app", None),
            ("github.com", "https://github.com.evil.com", None),
            ("github.com", "https://evilgithub.com", None),
            ("github.com", "https://github.com@evil.com", None),
            ("https://github.com", "http://github.com", None),
            ("github.com", "http://github.com", None),
            ("http://router.vn", "http://router.vn", Some(Exact)),
            ("http://router.vn", "https://router.vn", Some(Exact)),
            ("192.168.1.1", "http://192.168.1.1/login", Some(Exact)),
            ("192.168.1.1", "http://192.168.1.2/", None),
            (
                "https://10.0.0.5:9443",
                "https://10.0.0.5:9443/#!/auth",
                Some(Exact),
            ),
            ("https://10.0.0.5:9443", "https://10.0.0.5:8443/", None),
            ("http://localhost:3000", "http://localhost:4000", None),
            ("a.vn, https://b.vn", "https://b.vn/x", Some(Exact)),
            ("", "https://a.vn", None),
            ("khong phai url", "https://a.vn", None),
        ] {
            assert_eq!(check(saved, page), want, "{saved} trên {page}");
        }
        assert!(Page::web("file:///etc/passwd").is_none());
        assert!(Page::web("javascript:alert(1)").is_none());
    }

    #[test]
    fn capture_rules() {
        let mut doc = Document::default();
        let page = Page::web("https://portal.smartaio.vn/login").unwrap();
        assert_eq!(classify(&doc, &page, "trung", "1"), Capture::New);
        let id = doc.save("d", None, new_entry(&page, "trung", "1")).unwrap();
        assert_eq!(classify(&doc, &page, "Trung", "1"), Capture::Known);
        assert_eq!(classify(&doc, &page, "", "1"), Capture::Known);
        assert_eq!(
            classify(&doc, &page, "trung", "2"),
            Capture::Update(id.clone())
        );
        assert_eq!(classify(&doc, &page, "khac", "1"), Capture::New);
        doc.set_trashed("d", &id, true).unwrap();
        assert!(find(&doc, &page).is_empty());
    }

    #[test]
    fn android_apps() {
        let page = Page::app("android://AbC-_1@com.vcb", "VCB Digibank").unwrap();
        let fake = Page::app("android://khac@com.vcb", "VCB Digibank").unwrap();
        let mut doc = Document::default();
        store(&mut doc, "d", &page, "0900", "1").unwrap();
        assert_eq!(find(&doc, &page)[0].1.title, "VCB Digibank");
        assert!(find(&doc, &fake).is_empty());
        store(&mut doc, "d", &page, "0900", "2").unwrap();
        assert_eq!(doc.entries.len(), 1);

        let web = Page::web("https://vcb.com.vn").unwrap();
        let mut data = new_entry(&web, "a", "b");
        link(&mut data, &page);
        link(&mut data, &page);
        assert_eq!(data.url, "https://vcb.com.vn, android://AbC-_1@com.vcb");
        assert!(matches(&data, &web).is_some() && matches(&data, &page).is_some());
        // Tên gói trông như tên miền không được khớp với trang web.
        let odd = EntryData {
            url: "android://x@github.com".into(),
            ..Default::default()
        };
        assert!(matches(&odd, &Page::web("https://github.com").unwrap()).is_none());
        for bad in [
            "android://@a",
            "android://a",
            "android://a@b, https://evil.vn",
            "https://a@b",
        ] {
            assert!(Page::app(bad, "").is_none(), "{bad}");
        }
    }
}
