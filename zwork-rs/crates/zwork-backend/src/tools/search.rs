use crate::http_body::{self, CappedBody};
use serde_json::Value;
use std::time::Duration;

fn extract_tag(content: &str, tag: &str) -> String {
    let start_tag = format!("<{}>", tag);
    let end_tag = format!("</{}>", tag);
    if let Some(start_pos) = content.find(&start_tag) {
        if let Some(end_pos) = content[start_pos..].find(&end_tag) {
            return content[start_pos + start_tag.len()..start_pos + end_pos].trim().to_string();
        }
    }
    String::new()
}

fn extract_all_tags(content: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let start_tag = format!("<{}>", tag);
    let end_tag = format!("</{}>", tag);
    let mut current = content;
    while let Some(start_pos) = current.find(&start_tag) {
        if let Some(end_pos) = current[start_pos..].find(&end_tag) {
            let item = current[start_pos + start_tag.len()..start_pos + end_pos].trim().to_string();
            out.push(item);
            current = &current[start_pos + end_pos + end_tag.len()..];
        } else {
            break;
        }
    }
    out
}

/// Per-result cap so a handful of long pages can't flood the context.
const EXA_RESULT_CHARS: usize = 1500;

/// Pulls the result text out of Exa's MCP reply (one SSE `data:` line holding a
/// JSON-RPC response). None on an error, rate limit or empty result.
fn parse_exa_reply(body: &str) -> Option<String> {
    let json = body.lines().find_map(|l| l.strip_prefix("data:")).unwrap_or(body).trim();
    let reply: Value = serde_json::from_str(json).ok()?;
    let result = reply.get("result")?;
    if result.get("isError").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }
    let text = result.get("content")?.as_array()?.iter()
        .filter_map(|c| c.get("text").and_then(|t| t.as_str()))
        .collect::<Vec<_>>()
        .join("\n\n---\n\n");
    let results: Vec<String> = text.split("\n\n---\n\n")
        .map(|r| r.trim())
        .filter(|r| r.starts_with("Title:"))
        .map(|r| match r.char_indices().nth(EXA_RESULT_CHARS) {
            Some((i, _)) => format!("{}…", &r[..i]),
            None => r.to_string(),
        })
        .collect();
    (!results.is_empty()).then(|| results.join("\n\n---\n\n"))
}

/// Exa's hosted MCP endpoint needs no key; its free limits are per caller IP,
/// so each install gets its own allowance instead of sharing one account's pool.
async fn exa_search(query: &str, max_results: usize) -> Option<String> {
    let body = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "web_search_exa", "arguments": { "query": query, "numResults": max_results } }
    });
    let resp = reqwest::Client::builder().timeout(Duration::from_secs(20)).build().ok()?
        .post("https://mcp.exa.ai/mcp")
        .header("Accept", "application/json, text/event-stream")
        .json(&body)
        .send().await.ok()?;
    if !resp.status().is_success() {
        tracing::warn!("web_search: exa returned {}, falling back to Google News", resp.status());
        return None;
    }
    parse_exa_reply(&resp.text_capped(http_body::API).await.ok()?)
}

pub async fn execute_web_search(params: &Value) -> Result<String, String> {
    let query = params.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let max_results = (params.get("max_results").and_then(|v| v.as_u64()).unwrap_or(6) as usize).clamp(1, 10);

    if !query.is_empty() {
        if let Some(results) = exa_search(&query, max_results).await {
            crate::page_picture::found(&results);
            return Ok(format!("Results for: {}\n\n{}", query, results));
        }
        if let Some(results) = duckduckgo(&query, max_results).await {
            crate::page_picture::found(&results);
            return Ok(format!("Results for: {}\n\n{}", query, results));
        }
    }
    google_news(&query, max_results).await
}

/// Second source when Exa is rate-limited: DuckDuckGo's no-JavaScript results page (free, no key).
/// shortcut: scrapes HTML class names; returns None (falls to Google News) if DuckDuckGo changes them or shows a challenge.
async fn duckduckgo(query: &str, max_results: usize) -> Option<String> {
    let html = reqwest::Client::builder().timeout(Duration::from_secs(12)).build().ok()?
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", query)])
        .header("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15")
        .send().await.ok()?
        .text_capped(http_body::API).await.ok()?;
    parse_duckduckgo(&html, max_results)
}

fn parse_duckduckgo(html: &str, max_results: usize) -> Option<String> {
    let link = regex::Regex::new(r#"class="result__a"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#).ok()?;
    let snippet = regex::Regex::new(r#"class="result__snippet"[^>]*>(.*?)</a>"#).ok()?;
    let tags = regex::Regex::new(r"<[^>]+>").ok()?;
    let clean = |s: &str| tags.replace_all(s, "").replace("&amp;", "&").replace("&#x27;", "'").replace("&quot;", "\"").trim().to_string();
    let snippets: Vec<String> = snippet.captures_iter(html).map(|c| clean(&c[1])).collect();
    let rows: Vec<String> = link.captures_iter(html)
        .filter_map(|c| {
            let href = c[1].replace("&amp;", "&");
            // Result links go through DuckDuckGo's redirect: //duckduckgo.com/l/?uddg=<encoded url>&...
            let url = match reqwest::Url::parse(&format!("https:{href}")) {
                Ok(u) if href.contains("uddg=") => u.query_pairs().find(|(k, _)| k == "uddg")?.1.into_owned(),
                _ => href,
            };
            (!url.contains("duckduckgo.com/y.js")).then(|| (clean(&c[2]), url)) // skip ads
        })
        .take(max_results)
        .enumerate()
        .map(|(i, (title, url))| format!("Title: {title}\nURL: {url}\n{}", snippets.get(i).map(String::as_str).unwrap_or("")))
        .collect();
    (!rows.is_empty()).then(|| rows.join("\n\n---\n\n"))
}

/// Fallback, and the only source for an empty query (top headlines).
async fn google_news(query: &str, max_results: usize) -> Result<String, String> {
    let query = query.to_string();
    
    let mut base_url = "https://news.google.com/rss".to_string();
    let mut query_params = Vec::new();
    if !query.is_empty() {
        base_url = "https://news.google.com/rss/search".to_string();
        query_params.push(("q", query.clone()));
    }
    
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .build()
        .unwrap_or_default();
        
    let resp = client.get(&base_url)
        .query(&query_params)
        .header("User-Agent", "zWork/1.0 (+https://tryzwork.app)")
        .header("Accept", "application/rss+xml, application/xml;q=0.9, */*;q=0.8")
        .send()
        .await
        .map_err(|e| format!("Failed to connect to search engine: {}", e))?;
        
    let xml = resp.text_capped(http_body::API)
        .await
        .map_err(|e| format!("Failed to read search response: {}", e))?;
        
    let items = extract_all_tags(&xml, "item");
    let mut rows = Vec::new();
    
    for item in items.iter().take(max_results) {
        let title = extract_tag(item, "title");
        let link = extract_tag(item, "link");
        let pub_date = extract_tag(item, "pubDate");
        let source = extract_tag(item, "source");
        
        if title.is_empty() {
            continue;
        }
        
        let mut meta = Vec::new();
        if !source.is_empty() {
            meta.push(source);
        }
        if !pub_date.is_empty() {
            meta.push(pub_date);
        }
        
        if !meta.is_empty() {
            rows.push(format!("- {}\n  {}\n  {}", title, meta.join(" | "), link));
        } else {
            rows.push(format!("- {}\n  {}", title, link));
        }
    }
    
    if rows.is_empty() {
        return Ok("No web/news results found.".to_string());
    }
    
    let heading = if query.is_empty() {
        "Top current headlines".to_string()
    } else {
        format!("Results for: {}", query)
    };
    
    Ok(format!("{}\n\n{}", heading, rows.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::{parse_duckduckgo, parse_exa_reply};

    #[test]
    fn duckduckgo_parsing() {
        let html = r#"<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fa.com%2Fx&amp;rut=1">A &amp; B</a>
            <a class="result__snippet" href="x">first <b>hit</b></a>"#;
        assert_eq!(parse_duckduckgo(html, 5).unwrap(), "Title: A & B\nURL: https://a.com/x\nfirst hit");
        assert!(parse_duckduckgo("<html>challenge</html>", 5).is_none());
    }

    #[test]
    fn exa_reply_parsing() {
        let long = "x".repeat(2000);
        let body = format!(
            "event: message\ndata: {}\n",
            serde_json::json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text",
                "text": format!("Title: A\nURL: https://a\nHighlights:\nfirst\n\n---\n\nTitle: B\nURL: https://b\nHighlights:\n{long}")}]}})
        );
        let out = parse_exa_reply(&body).unwrap();
        assert!(out.starts_with("Title: A\nURL: https://a"));
        assert!(out.contains("\n\n---\n\nTitle: B"));
        assert!(out.ends_with('…') && out.len() < 2000 + 100);

        let err = r#"data: {"jsonrpc":"2.0","id":1,"result":{"isError":true,"content":[{"type":"text","text":"rate limited"}]}}"#;
        assert_eq!(parse_exa_reply(err), None);
        assert_eq!(parse_exa_reply(r#"data: {"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"x"}}"#), None);
        assert_eq!(parse_exa_reply("<html>502</html>"), None);
    }
}
