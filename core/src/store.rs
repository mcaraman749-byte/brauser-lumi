//! История и закладки.

use std::collections::HashMap;

use crate::json::Json;
use crate::urls;

const HISTORY_LIMIT: usize = 3000;

#[derive(Debug, Clone, PartialEq)]
pub struct Visit {
    pub url: String,
    pub title: String,
    /// Секунды с 1970 года.
    pub time: u64,
}

/// Записи идут от старых к новым.
#[derive(Debug, Default)]
pub struct History {
    visits: Vec<Visit>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub title: String,
    pub url: String,
}

impl History {
    pub fn add(&mut self, url: &str, time: u64) {
        if let Some(last) = self.visits.last_mut() {
            if last.url == url {
                last.time = time;
                return;
            }
        }
        self.visits.push(Visit {
            url: url.to_string(),
            title: String::new(),
            time,
        });
        if self.visits.len() > HISTORY_LIMIT {
            self.visits.drain(..self.visits.len() - HISTORY_LIMIT);
        }
    }

    pub fn set_title(&mut self, url: &str, title: &str) {
        if let Some(visit) = self.visits.iter_mut().rev().take(30).find(|v| v.url == url) {
            visit.title = title.to_string();
        }
    }

    /// Новые сверху.
    pub fn search(&self, query: &str, limit: usize) -> Vec<&Visit> {
        let query = query.trim().to_lowercase();
        self.visits
            .iter()
            .rev()
            .filter(|v| {
                query.is_empty()
                    || v.url.to_lowercase().contains(&query)
                    || v.title.to_lowercase().contains(&query)
            })
            .take(limit)
            .collect()
    }

    pub fn remove(&mut self, url: &str, time: u64) {
        self.visits.retain(|v| !(v.url == url && v.time == time));
    }

    pub fn clear(&mut self) {
        self.visits.clear();
    }

    /// Самые посещаемые сайты (по одному на домен).
    pub fn top_sites(&self, limit: usize) -> Vec<Site> {
        let mut counts: HashMap<String, (usize, usize, String)> = HashMap::new();
        for (index, visit) in self.visits.iter().enumerate() {
            let (Some(host), Some((scheme, rest))) =
                (urls::host(&visit.url), visit.url.split_once("://"))
            else {
                continue;
            };
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            let entry = counts.entry(host).or_default();
            entry.0 += 1;
            entry.1 = index;
            entry.2 = format!("{scheme}://{authority}/");
        }
        let mut list: Vec<_> = counts.into_iter().collect();
        list.sort_by_key(|(_, (count, last, _))| std::cmp::Reverse((*count, *last)));
        list.into_iter()
            .take(limit)
            .map(|(host, (_, _, url))| Site {
                title: host.strip_prefix("www.").unwrap_or(&host).to_string(),
                url,
            })
            .collect()
    }

    pub fn to_json(&self) -> Json {
        self.visits.iter().map(visit_json).collect()
    }

    pub fn from_json(json: &Json) -> Self {
        let visits = json
            .items()
            .iter()
            .filter(|item| !item.str("url").is_empty())
            .map(|item| Visit {
                url: item.str("url").to_string(),
                title: item.str("title").to_string(),
                time: item.int("time").unwrap_or(0),
            })
            .collect();
        History { visits }
    }
}

pub fn visit_json(visit: &Visit) -> Json {
    Json::obj([
        ("url", visit.url.as_str().into()),
        ("title", visit.title.as_str().into()),
        ("time", visit.time.into()),
    ])
}

#[derive(Debug, Default)]
pub struct Bookmarks {
    items: Vec<Site>,
}

impl Bookmarks {
    pub fn items(&self) -> &[Site] {
        &self.items
    }

    pub fn contains(&self, url: &str) -> bool {
        self.items.iter().any(|b| b.url == url)
    }

    /// Возвращает true, если закладка добавлена, false — если убрана.
    pub fn toggle(&mut self, url: &str, title: &str) -> bool {
        if self.contains(url) {
            self.remove(url);
            return false;
        }
        self.items.push(Site {
            url: url.to_string(),
            title: title.to_string(),
        });
        true
    }

    pub fn remove(&mut self, url: &str) {
        self.items.retain(|b| b.url != url);
    }

    pub fn to_json(&self) -> Json {
        self.items.iter().map(site_json).collect()
    }

    pub fn from_json(json: &Json) -> Self {
        let items = json
            .items()
            .iter()
            .filter(|item| !item.str("url").is_empty())
            .map(|item| Site {
                url: item.str("url").to_string(),
                title: item.str("title").to_string(),
            })
            .collect();
        Bookmarks { items }
    }
}

pub fn site_json(site: &Site) -> Json {
    Json::obj([
        ("url", site.url.as_str().into()),
        ("title", site.title.as_str().into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedupes_and_ranks() {
        let mut h = History::default();
        h.add("https://a.com/1", 1);
        h.add("https://a.com/1", 2);
        h.add("https://www.b.com/", 3);
        h.add("https://a.com/2", 4);
        h.set_title("https://a.com/2", "Два");
        assert_eq!(h.search("", 10).len(), 3);
        assert_eq!(h.search("два", 10)[0].url, "https://a.com/2");
        let top = h.top_sites(5);
        assert_eq!(top[0].title, "a.com");
        assert_eq!(top[0].url, "https://a.com/");
        assert_eq!(top[1].title, "b.com");
    }

    #[test]
    fn bookmarks_toggle() {
        let mut b = Bookmarks::default();
        assert!(b.toggle("https://a.com", "A"));
        assert!(!b.toggle("https://a.com", "A"));
        assert!(b.items().is_empty());
    }
}
