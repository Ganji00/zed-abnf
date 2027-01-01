use lsp_server::{Connection, Message, Notification, Request, Response};
use serde_json::{Value, json};

const URI: &str = "file:///test.abnf";

struct Client {
    connection: Connection,
    server: std::thread::JoinHandle<()>,
}

impl Client {
    fn start(options: Value) -> Self {
        let (server, connection) = Connection::memory();
        let server = std::thread::spawn(move || abnf_language_server::run(server).unwrap());
        let client = Self { connection, server };
        let result = client
            .request("initialize", json!({ "capabilities": {}, "initializationOptions": options }));
        assert_eq!(result.unwrap()["capabilities"]["positionEncoding"], "utf-16");
        client.notify("initialized", json!({}));
        client
    }

    fn notify(&self, method: &str, params: Value) {
        self.connection.sender.send(Notification::new(method.into(), params).into()).unwrap();
    }

    fn open(&self, text: &str) -> Value {
        let document = json!({ "uri": URI, "languageId": "abnf", "version": 1, "text": text });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
        self.diagnostics()
    }

    fn receive(&self) -> Message {
        self.connection.receiver.recv_timeout(std::time::Duration::from_secs(10)).unwrap()
    }

    fn diagnostics(&self) -> Value {
        match self.receive() {
            Message::Notification(message) => message.params,
            other => panic!("expected diagnostics, got {other:?}"),
        }
    }

    fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        let request = Request::new(1.into(), method.into(), params);
        self.connection.sender.send(request.into()).unwrap();
        loop {
            if let Message::Response(Response { response_result, .. }) = self.receive() {
                return response_result.map_err(|error| error.message);
            }
        }
    }

    fn stop(self) {
        self.request("shutdown", Value::Null).unwrap();
        self.notify("exit", Value::Null);
        self.server.join().unwrap();
    }
}

fn at(line: u32, character: u32) -> Value {
    json!({
        "textDocument": { "uri": URI },
        "position": { "line": line, "character": character },
        "context": { "includeDeclaration": true, "triggerKind": 1 },
        "newName": "renamed",
    })
}

#[test]
fn serves_a_session() {
    let client = Client::start(Value::Null);
    let published = client.open("a = b\n");
    assert_eq!(published["version"], 1);
    assert_eq!(published["diagnostics"].as_array().unwrap().len(), 1);

    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": URI, "version": 2 },
            "contentChanges": [{
                "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } },
                "text": "b = \"x\"\n"
            }]
        }),
    );
    let published = client.diagnostics();
    assert_eq!(published["version"], 2);
    assert_eq!(published["diagnostics"], json!([]));

    let definition = client.request("textDocument/definition", at(0, 4)).unwrap();
    assert_eq!(definition[0]["range"]["start"], json!({ "line": 1, "character": 0 }));
    let references = client.request("textDocument/references", at(0, 4)).unwrap();
    assert_eq!(references.as_array().unwrap().len(), 2);
    let highlights = client.request("textDocument/documentHighlight", at(0, 4)).unwrap();
    assert_eq!(highlights.as_array().unwrap().len(), 2);
    let hover = client.request("textDocument/hover", at(0, 4)).unwrap();
    assert_eq!(hover["contents"]["kind"], "markdown");
    let completion = client.request("textDocument/completion", at(0, 4)).unwrap();
    assert!(completion.as_array().unwrap().len() > 16);
    assert!(client.request("textDocument/prepareRename", at(0, 4)).unwrap().is_object());
    let rename = client.request("textDocument/rename", at(0, 4)).unwrap();
    assert_eq!(rename["changes"][URI].as_array().unwrap().len(), 2);

    assert!(client.request("textDocument/rename", at(0, 2)).is_err());
    assert!(client.request("textDocument/hover", json!({})).is_err());
    assert!(client.request("textDocument/unknown", json!({})).is_err());

    client.notify("textDocument/didClose", json!({ "textDocument": { "uri": URI } }));
    assert_eq!(client.diagnostics()["diagnostics"], json!([]));
    assert_eq!(client.request("textDocument/hover", at(0, 4)).unwrap(), Value::Null);
    client.stop();
}

#[test]
fn can_ignore_undefined_rules() {
    let client = Client::start(json!({ "undefinedRules": false }));
    assert_eq!(client.open("a = b\n")["diagnostics"], json!([]));
    client.stop();
}
