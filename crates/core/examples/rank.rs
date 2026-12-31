//! Ranks the topics in a reply of the Hacker News search API, read from stdin.
//! `make demo` runs it on recent stories.

use std::error::Error;
use std::io;

use community_pulse::{Baseline, Post, compute};
use serde_json::Value;

fn main() -> Result<(), Box<dyn Error>> {
    let reply: Value = serde_json::from_reader(io::stdin())?;
    let hits = reply["hits"].as_array().ok_or("the reply has no hits")?;
    let text = |hit: &Value, field: &str| hit[field].as_str().unwrap_or_default().to_string();
    let posts: Vec<Post> = hits
        .iter()
        .map(|hit| Post {
            id: text(hit, "objectID"),
            title: text(hit, "title"),
            content: text(hit, "story_text"),
            author: text(hit, "author"),
            ..Post::default()
        })
        .collect();

    let pulse = compute(&posts, &Baseline::new());
    println!("{} topics in {} posts", pulse.topics.len(), posts.len());
    println!("{:>5}  {:>8}  topic", "pulse", "mentions");
    for topic in &pulse.topics {
        let example = topic.sample_posts.first().map_or("", |p| &p.title);
        println!(
            "{:>5.2}  {:>8}  {}: {example}",
            topic.pulse_score, topic.mention_count, topic.label
        );
    }
    Ok(())
}
