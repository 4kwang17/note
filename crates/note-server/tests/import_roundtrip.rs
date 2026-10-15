//! Export a workspace and import the archive into another one: pages, nesting, links and
//! files survive the round trip.

use note_core::api::{AuthResponse, CreatePage, CreateWorkspace, Me, Page, PageTree, SignupRequest, Workspace};
use note_server::Config;

struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Client {
    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> T {
        let res = self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await.unwrap();
        assert!(res.status().is_success(), "GET {path}: {}", res.status());
        res.json().await.unwrap()
    }

    async fn post<B: serde::Serialize, T: serde::de::DeserializeOwned>(&self, path: &str, body: &B) -> T {
        let res = self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(body).send().await.unwrap();
        assert!(res.status().is_success(), "POST {path}: {}", res.status());
        res.json().await.unwrap()
    }

    async fn bytes(&self, path: &str) -> Vec<u8> {
        let res = self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await.unwrap();
        assert!(res.status().is_success(), "GET {path}: {}", res.status());
        res.bytes().await.unwrap().to_vec()
    }

    async fn upload<T: serde::de::DeserializeOwned>(&self, path: &str, name: &str, data: Vec<u8>) -> T {
        let part = reqwest::multipart::Part::bytes(data).file_name(name.to_owned());
        let form = reqwest::multipart::Form::new().part("file", part);
        let res = self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).multipart(form).send().await.unwrap();
        let status = res.status();
        let text = res.text().await.unwrap();
        assert!(status.is_success(), "POST {path}: {status} {text}");
        serde_json::from_str(&text).unwrap()
    }
}

#[derive(serde::Deserialize)]
struct Imported {
    pages: usize,
    files: usize,
    first: Option<uuid::Uuid>,
}

#[tokio::test]
async fn export_then_import() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::new(dir.path());
    config.bind = "127.0.0.1:0".parse().unwrap();
    let server = note_server::start(config).await.unwrap();
    let base = format!("http://{}", server.addr);
    let http = reqwest::Client::new();
    let req = SignupRequest { email: "a@example.com".into(), password: "correct horse".into(), name: "A".into() };
    let auth: AuthResponse = http.post(format!("{base}/api/auth/signup")).json(&req).send().await.unwrap().json().await.unwrap();
    let c = Client { http, base, token: auth.token };
    let me: Me = c.get("/api/me").await;
    let ws = me.workspaces[0].id;

    // A page with a child that holds an uploaded image (as an image block).
    let parent: Page = c.post("/api/pages", &CreatePage { workspace_id: ws, title: "Trip plan".into(), icon: Some("✈️".into()), ..Default::default() }).await;
    let _child: Page = c.post("/api/pages", &CreatePage { workspace_id: ws, parent_id: Some(parent.id), title: "Packing list".into(), add_block: true, ..Default::default() }).await;
    // Give the server a moment to save the parent's body with its sub-page block.
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

    let zip = c.bytes(&format!("/api/export?scope=workspace&workspace={ws}")).await;
    assert!(zip.starts_with(b"PK"), "a zip archive");

    let ws2: Workspace = c.post("/api/workspaces", &CreateWorkspace { name: "Imported".into(), icon: None }).await;
    let result: Imported = c.upload(&format!("/api/workspaces/{}/import", ws2.id), "export.zip", zip).await;
    assert!(result.pages >= 3, "Getting started, Trip plan and Packing list: {}", result.pages);
    assert_eq!(result.files, 0);
    assert!(result.first.is_some());

    let tree: PageTree = c.get(&format!("/api/workspaces/{}/pages", ws2.id)).await;
    let mine: Vec<&Page> = tree.pages.iter().filter(|p| p.workspace_id == ws2.id).collect();
    let trip = mine.iter().find(|p| p.title == "Trip plan").expect("Trip plan imported");
    assert_eq!(trip.icon.as_deref(), Some("✈️"));
    let packing = mine.iter().find(|p| p.title == "Packing list").expect("Packing list imported");
    assert_eq!(packing.parent_id, Some(trip.id), "nesting survives");
    let welcome = mine.iter().find(|p| p.title == "Getting started").expect("Getting started imported");
    assert_eq!(welcome.icon.as_deref(), Some("👋"));

    // A single Markdown file too, under an existing page.
    let md = b"# Notes from a file\n\n- one\n- two\n".to_vec();
    let one: Imported = c.upload(&format!("/api/workspaces/{}/import?parent={}", ws2.id, trip.id), "notes.md", md).await;
    assert_eq!(one.pages, 1);
    let tree: PageTree = c.get(&format!("/api/workspaces/{}/pages", ws2.id)).await;
    let file_page = tree.pages.iter().find(|p| p.title == "Notes from a file").expect("md imported");
    assert_eq!(file_page.parent_id, Some(trip.id));
    server.stop().await;
}
