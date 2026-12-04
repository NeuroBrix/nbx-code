//! The API client against a scripted local server: what it sends, what it reads, what it refuses, how it stops.
use nibux_api::{ApiError, Cancel, Delta, Effort, EffortParam, Finish, HttpTransport, Request, Sampling, SlowPlan, Thinking, Timeouts, Transport};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// A server that accepts ONE connection, hands the request (head, body) to the test, then lets `respond` write.
fn serve(respond: impl FnOnce(&mut TcpStream) + Send + 'static) -> (String, mpsc::Receiver<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/v1", listener.local_addr().unwrap().port());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let (mut head, mut length) = (String::new(), 0usize);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = v.trim().parse().unwrap();
            }
            head.push_str(&line);
        }
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body).unwrap();
        let _ = tx.send((head, serde_json::from_slice(&body).unwrap_or(Value::Null)));
        respond(&mut stream);
    });
    (url, rx)
}

fn sse(events: &[Value]) -> String {
    let mut body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    body.push_str("data: [DONE]\n\n");
    format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{body}")
}

fn chunk(delta: Value, finish: Value) -> Value {
    json!({"id": "chatcmpl-1", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})
}

fn request() -> Request {
    Request { model: "granite".to_string(), messages: vec![json!({"role": "user", "content": "hi"})],
              tools: vec![json!({"type": "function", "function": {"name": "shell", "parameters": {"type": "object"}}})],
              max_tokens: Some(64), sampling: Sampling::REPRODUCIBLE, tool_choice: None, one_call_a_turn: false, accept_slow: false }
}

fn quick() -> Timeouts {
    Timeouts { connect: Duration::from_secs(2), first_byte: Duration::from_secs(2), between_bytes: Duration::from_millis(400) }
}

fn complete(url: &str, key: Option<&str>) -> (Result<nibux_api::Completion, ApiError>, Vec<Delta>) {
    let transport = HttpTransport::new(url, key.map(str::to_string), quick()).unwrap();
    let mut seen = Vec::new();
    let done = transport.complete(&request(), &mut |d: &Delta| seen.push(d.clone()), &Cancel::new());
    (done, seen)
}

#[test]
fn a_streamed_answer_is_read_delta_by_delta_with_its_usage_and_stop_reason() {
    let (url, sent) = serve(|s| {
        let body = sse(&[chunk(json!({"role": "assistant"}), Value::Null), chunk(json!({"content": "Hel"}), Value::Null),
                         chunk(json!({"content": "lo"}), Value::Null), chunk(json!({}), json!("stop")),
                         json!({"choices": [], "usage": {"prompt_tokens": 7, "completion_tokens": 2, "total_tokens": 9}})]);
        s.write_all(body.as_bytes()).unwrap();
    });
    let (done, seen) = complete(&url, Some("secret-key"));
    let done = done.unwrap();
    assert_eq!(seen, vec![Delta::Text("Hel".to_string()), Delta::Text("lo".to_string())]);
    assert_eq!((done.content.as_str(), done.finish.clone(), done.tool_calls.len()), ("Hello", Finish::Stop, 0));
    assert_eq!(done.usage.map(|u| (u.prompt_tokens, u.completion_tokens)), Some((7, 2)));
    let (head, body) = sent.recv().unwrap();
    assert!(head.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"), "{head}");
    assert!(head.contains("Authorization: Bearer secret-key\r\n") && head.contains("Host: 127.0.0.1"), "{head}");
    assert_eq!(body["model"], "granite");
    assert_eq!((body["stream"].clone(), body["stream_options"]["include_usage"].clone()), (json!(true), json!(true)));
    assert_eq!((body["max_tokens"].clone(), body["temperature"].clone()), (json!(64), json!(0.0)));
    assert_eq!(body["tools"][0]["function"]["name"], "shell");
    assert_eq!(body["messages"][0]["content"], "hi");
}

#[test]
fn no_key_means_no_authorization_header_and_no_tools_means_no_tools_field() {
    let (url, sent) = serve(|s| s.write_all(sse(&[chunk(json!({"content": "x"}), json!("stop"))]).as_bytes()).unwrap());
    let transport = HttpTransport::new(&url, None, quick()).unwrap();
    let mut req = request();
    req.tools.clear();
    transport.complete(&req, &mut |_| {}, &Cancel::new()).unwrap();
    let (head, body) = sent.recv().unwrap();
    assert!(!head.to_ascii_lowercase().contains("authorization"), "{head}");
    assert!(body.get("tools").is_none(), "{body}");
}

#[test]
fn a_tool_call_is_read_whole_in_one_delta_or_in_fragments() {
    let whole = vec![chunk(json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function",
                                 "function": {"name": "shell", "arguments": "{\"command\":\"ls\"}"}}]}), Value::Null),
                     chunk(json!({}), json!("tool_calls"))];
    let pieces = vec![chunk(json!({"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": "shell", "arguments": ""}}]}), Value::Null),
                      chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": "{\"comm"}}]}), Value::Null),
                      chunk(json!({"tool_calls": [{"index": 0, "function": {"arguments": "and\":\"ls\"}"}}]}), Value::Null),
                      chunk(json!({}), json!("tool_calls"))];
    for events in [whole, pieces] {
        let (url, _sent) = serve(move |s| s.write_all(sse(&events).as_bytes()).unwrap());
        let (done, seen) = complete(&url, None);
        let done = done.unwrap();
        assert_eq!(done.finish, Finish::ToolCalls);
        assert_eq!(done.tool_calls.len(), 1);
        let call = &done.tool_calls[0];
        assert_eq!((call.id.as_str(), call.name.as_str(), call.arguments.as_str()), ("call_1", "shell", "{\"command\":\"ls\"}"));
        assert_eq!(seen, vec![Delta::ToolCall(call.clone())], "a call is announced once, whole");
    }
}

#[test]
fn a_turn_cut_by_the_token_bound_says_length() {
    let (url, _sent) = serve(|s| s.write_all(sse(&[chunk(json!({"content": "half an ans"}), json!("length"))]).as_bytes()).unwrap());
    assert_eq!(complete(&url, None).0.unwrap().finish, Finish::Length);
}

#[test]
fn a_chunked_body_is_read_like_a_plain_one() {
    let (url, _sent) = serve(|s| {
        let a = format!("data: {}\n\n", chunk(json!({"content": "one "}), Value::Null));
        let b = format!("data: {}\n\ndata: [DONE]\n\n", chunk(json!({"content": "two"}), json!("stop")));
        let (b1, b2) = b.split_at(17);
        let mut out = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n".to_string();
        for part in [a.as_str(), b1, b2] {
            out.push_str(&format!("{:x}\r\n{part}\r\n", part.len()));
        }
        out.push_str("0\r\n\r\n");
        s.write_all(out.as_bytes()).unwrap();
    });
    assert_eq!(complete(&url, None).0.unwrap().content, "one two");
}

#[test]
fn a_refusal_of_the_server_is_returned_whole() {
    let (url, _sent) = serve(|s| {
        let body = json!({"error": {"message": "this model's template declares no tool contract: `tools` is refused",
                                    "type": "invalid_request_error", "param": "tools", "code": "unsupported"}}).to_string();
        s.write_all(format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });
    match complete(&url, None).0 {
        Err(ApiError::Refused { status, message, param, code }) => {
            assert_eq!(status, 400);
            assert_eq!(message, "this model's template declares no tool contract: `tools` is refused");
            assert_eq!((param.as_deref(), code.as_deref()), (Some("tools"), Some("unsupported")));
        }
        other => panic!("a refusal must come back as the server said it, got {other:?}"),
    }
}

#[test]
fn a_cancel_from_another_thread_ends_the_read_at_once_and_the_server_sees_the_connection_close() {
    let (closed_tx, closed_rx) = mpsc::channel();
    let (url, _sent) = serve(move |s| {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n";
        s.write_all(format!("{head}data: {}\n\n", chunk(json!({"content": "thinking"}), Value::Null)).as_bytes()).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut probe = [0u8; 1];
        let n = s.read(&mut probe);                                   // returns 0 when the client closes
        let _ = closed_tx.send(matches!(n, Ok(0)));
    });
    let mut timeouts = quick();
    timeouts.between_bytes = Duration::from_secs(30);                 // the cancel must not be the timeout
    let transport = HttpTransport::new(&url, None, timeouts).unwrap();
    let cancel = Cancel::new();
    let handle = cancel.clone();
    let stopper = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        handle.cancel();
    });
    let started = Instant::now();
    let mut seen = Vec::new();
    let done = transport.complete(&request(), &mut |d: &Delta| seen.push(d.clone()), &cancel);
    stopper.join().unwrap();
    assert!(matches!(done, Err(ApiError::Cancelled)), "{done:?}");
    assert!(started.elapsed() < Duration::from_secs(3), "the read did not end at the cancel: {:?}", started.elapsed());
    assert_eq!(seen, vec![Delta::Text("thinking".to_string())], "what was read before the cancel was delivered");
    assert_eq!(closed_rx.recv_timeout(Duration::from_secs(6)), Ok(true), "the server must see the connection close");
}

/// A server that took the request and is still working on it: it says nothing and reads nothing (a model computing
/// its answer). A cancel must end the wait for the first byte at once, without the server's help: it is the user's
/// Ctrl-C, and the server may hold the connection for minutes.
#[test]
fn a_cancel_ends_the_wait_for_a_server_that_says_and_reads_nothing() {
    let (url, sent) = serve(|_s| thread::sleep(Duration::from_secs(20)));
    let mut timeouts = quick();
    timeouts.first_byte = Duration::from_secs(30);                   // the cancel must not be the timeout
    let transport = HttpTransport::new(&url, None, timeouts).unwrap();
    let cancel = Cancel::new();
    let handle = cancel.clone();
    let stopper = thread::spawn(move || {
        sent.recv_timeout(Duration::from_secs(10)).expect("precondition: the request reached the server");
        thread::sleep(Duration::from_millis(200));                    // the client now waits for the first byte
        handle.cancel();
        Instant::now()
    });
    let done = transport.complete(&request(), &mut |_: &Delta| {}, &cancel);
    let ended = Instant::now();
    let cancelled = stopper.join().unwrap();
    assert!(matches!(done, Err(ApiError::Cancelled)), "{done:?}");
    assert!(ended.duration_since(cancelled) < Duration::from_secs(3), "the wait did not end at the cancel: {:?}", ended.duration_since(cancelled));
}

#[test]
fn a_cancel_given_before_the_call_sends_nothing() {
    let cancel = Cancel::new();
    cancel.cancel();
    let transport = HttpTransport::new("http://127.0.0.1:9/v1", None, quick()).unwrap();
    assert!(matches!(transport.complete(&request(), &mut |_| {}, &cancel), Err(ApiError::Cancelled)));
}

#[test]
fn a_server_that_stops_talking_is_a_timeout_that_says_which() {
    let (url, _sent) = serve(|s| {
        s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\ndata: {}\n\n", chunk(json!({"content": "a"}), Value::Null)).as_bytes()).unwrap();
        thread::sleep(Duration::from_secs(3));
    });
    match complete(&url, None).0 {
        Err(ApiError::Timeout(which)) => assert!(which.contains("between"), "{which}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_stream_that_ends_without_its_end_is_not_a_completion() {
    let (url, _sent) = serve(|s| {
        s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {}\n\n", chunk(json!({"content": "cut"}), Value::Null)).as_bytes()).unwrap();
    });
    assert!(matches!(complete(&url, None).0, Err(ApiError::Protocol(_))), "a cut stream must not pass for a whole answer");
}

#[test]
fn an_address_this_transport_cannot_speak_to_is_refused_by_name() {
    let ftp = HttpTransport::new("ftp://api.example.com/v1", None, quick()).unwrap_err();
    assert!(ftp.to_string().contains("https://") && ftp.to_string().contains("http://"), "{ftp}");
    assert!(HttpTransport::new("127.0.0.1:8765", None, quick()).is_err());
    assert!(HttpTransport::new("http://127.0.0.1:notaport/v1", None, quick()).is_err());
}

#[test]
fn nobody_listening_is_a_connection_error_not_a_hang() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let transport = HttpTransport::new(&format!("http://127.0.0.1:{port}/v1"), None, quick()).unwrap();
    assert!(matches!(transport.complete(&request(), &mut |_| {}, &Cancel::new()), Err(ApiError::Connect(_))));
}

#[test]
fn a_required_call_and_one_call_a_turn_are_asked_of_the_server_and_only_then() {
    let (url, sent) = serve(|s| s.write_all(sse(&[chunk(json!({"content": "x"}), json!("stop"))]).as_bytes()).unwrap());
    let transport = HttpTransport::new(&url, None, quick()).unwrap();
    let mut req = request();
    req.tool_choice = Some("required".to_string());
    req.one_call_a_turn = true;
    transport.complete(&req, &mut |_| {}, &Cancel::new()).unwrap();
    let (_, body) = sent.recv().unwrap();
    assert_eq!((body["tool_choice"].clone(), body["parallel_tool_calls"].clone()), (json!("required"), json!(false)));
    let (url, sent) = serve(|s| s.write_all(sse(&[chunk(json!({"content": "x"}), json!("stop"))]).as_bytes()).unwrap());
    HttpTransport::new(&url, None, quick()).unwrap().complete(&request(), &mut |_| {}, &Cancel::new()).unwrap();
    let (_, body) = sent.recv().unwrap();
    assert!(body.get("tool_choice").is_none() && body.get("parallel_tool_calls").is_none(), "{body}");
}

/// The session's sampling is sent as asked; `top_p` only when one is set (the server's own otherwise).
#[test]
fn the_sampling_is_sent_as_asked_and_top_p_only_when_set() {
    let (url, rx) = serve(|s| { let _ = s.write_all(sse(&[chunk(json!({"content": "ok"}), json!("stop"))]).as_bytes()); });
    let transport = HttpTransport::new(&url, None, quick()).unwrap();
    let asked = Request { sampling: Sampling { temperature: 0.7, top_p: Some(0.9), thinking: None }, ..request() };
    transport.complete(&asked, &mut |_| {}, &Cancel::new()).unwrap();
    let (_, body) = rx.recv().unwrap();
    assert_eq!((body["temperature"].as_f64(), body["top_p"].as_f64()), (Some(0.7), Some(0.9)), "{body}");
    let (url, rx) = serve(|s| { let _ = s.write_all(sse(&[chunk(json!({"content": "ok"}), json!("stop"))]).as_bytes()); });
    HttpTransport::new(&url, None, quick()).unwrap().complete(&request(), &mut |_| {}, &Cancel::new()).unwrap();
    let (_, body) = rx.recv().unwrap();
    assert_eq!((body["temperature"].as_f64(), body.get("top_p")), (Some(0.0), None), "{body}");
    assert_eq!(Sampling::REPRODUCIBLE.recorded(), None, "a reproducible request records nothing more than before");
    assert_eq!(Sampling { temperature: 0.7, top_p: None, thinking: None }.recorded(), Some(json!({"temperature": 0.7})));
}

/// The effort in the words of the server's way (design page §36): `reasoning_effort` (off said `none`, the
/// OpenAI word), or `chat_template_kwargs.enable_thinking` (off: nothing, since a template that does not declare the key
/// is refused by name); nothing when no way is asked.
#[test]
fn the_thinking_asked_is_sent_in_the_words_of_its_way_and_recorded_as_sent() {
    let cases = [(Some(Thinking { effort: Effort::High, param: EffortParam::ReasoningEffort }), json!({"reasoning_effort": "high"})),
                 (Some(Thinking { effort: Effort::Off, param: EffortParam::ReasoningEffort }), json!({"reasoning_effort": "none"})),
                 (Some(Thinking { effort: Effort::Low, param: EffortParam::ChatTemplateKwargs }), json!({"chat_template_kwargs": {"enable_thinking": true}})),
                 (Some(Thinking { effort: Effort::Off, param: EffortParam::ChatTemplateKwargs }), json!({})),
                 (Some(Thinking { effort: Effort::High, param: EffortParam::None }), json!({})),
                 (None, json!({}))];
    for (thinking, sent) in cases {
        let (url, rx) = serve(|s| { let _ = s.write_all(sse(&[chunk(json!({"content": "ok"}), json!("stop"))]).as_bytes()); });
        let sampling = Sampling { thinking, ..Sampling::REPRODUCIBLE };
        HttpTransport::new(&url, None, quick()).unwrap().complete(&Request { sampling, ..request() }, &mut |_| {}, &Cancel::new()).unwrap();
        let (_, body) = rx.recv().unwrap();
        for key in ["reasoning_effort", "chat_template_kwargs"] {
            assert_eq!(body.get(key), sent.get(key), "{thinking:?}: {body}");
        }
        let recorded = sampling.recorded().unwrap_or(json!({}));
        assert_eq!(recorded, sent, "{thinking:?}: the request event records what was sent");
    }
}

/// Who the server says serves the model (`/v1/models`): the entry with its id; a name the list does not hold is
/// read from the list's only entry (a server of one model, named otherwise), never from another model's entry.
#[test]
fn the_models_list_says_who_serves_the_model() {
    let two = json!({"object": "list", "data": [{"id": "a", "owned_by": "vllm"}, {"id": "m", "owned_by": "llamacpp"}]}).to_string();
    let one = json!({"object": "list", "data": [{"id": "a", "owned_by": "vllm"}]}).to_string();
    for (list, model, owner) in [(&two, "m", Some("llamacpp")), (&two, "unlisted", None), (&one, "unlisted", Some("vllm"))] {
        let text = list.clone();
        let (url, rx) = serve(move |s| {
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).as_bytes());
        });
        let entry = HttpTransport::new(&url, None, quick()).unwrap().model_entry(model).unwrap();
        assert_eq!(entry.as_ref().and_then(|e| e["owned_by"].as_str()), owner, "{model}");
        assert!(rx.recv().unwrap().0.starts_with("GET /v1/models HTTP/1.1"));
    }
    let (url, _) = serve(|s| { let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found"); });
    assert!(HttpTransport::new(&url, None, quick()).unwrap().model_entry("m").is_err(), "a server without the list says so");
}

/// The answer ends at its end marker (`data: [DONE]`): what the connection does after it is not waited for. A server
/// that keeps the connection open (or, on Windows, resets it as it closes) must not fail a turn already complete.
#[test]
fn the_answer_ends_at_its_end_marker_and_the_connection_after_it_is_not_waited_for() {
    for chunked in [false, true] {
        let (url, _rx) = serve(move |s| {
            let events = [chunk(json!({"content": "ok"}), json!("stop"))];
            let body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect::<String>() + "data: [DONE]\n\n";
            let out = if chunked {
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n", body.len())
            } else {
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{body}")
            };
            let _ = s.write_all(out.as_bytes());
            thread::sleep(Duration::from_secs(3));                  // held open, longer than the wait between bytes
        });
        let started = std::time::Instant::now();
        let (done, _) = complete(&url, None);
        assert_eq!(done.map(|c| c.content).ok().as_deref(), Some("ok"), "chunked {chunked}: the turn is complete at [DONE]");
        assert!(started.elapsed() < Duration::from_secs(2), "chunked {chunked}: waited {:?} after [DONE]", started.elapsed());
    }
}

/// The NeuroBrix server's answer when the plan it chose is very slow (CPU offload or the CPU alone on a machine with an
/// accelerator, or an estimate of an hour or more): a flat JSON body under 409, not the OpenAI error object.
fn slow_plan_body() -> String {
    json!({"error": "slow_plan_consent_required", "model": "acme/big-32b", "strategy": "cpu_offload",
           "strategy_label": "CPU offload (weights streamed from system RAM)", "estimate_s": 7200,
           "estimate_display": "~2h 00m (~0.4 tok/s)", "estimate_rate": {"value": 0.4, "unit": "tok/s"},
           "message": "Loading acme/big-32b requires CPU offload (estimated: ~2h 00m (~0.4 tok/s)). This may take a very long time."})
        .to_string()
}

#[test]
fn a_slow_plan_that_needs_consent_comes_back_by_name_with_its_estimate() {
    let (url, _sent) = serve(|s| {
        let body = slow_plan_body();
        s.write_all(format!("HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });
    match complete(&url, None).0 {
        Err(ApiError::SlowPlan(plan)) => {
            assert_eq!(plan.model, "acme/big-32b");
            assert_eq!(plan.strategy_label, "CPU offload (weights streamed from system RAM)");
            assert_eq!(plan.estimate_display, "~2h 00m (~0.4 tok/s)");
            assert!(plan.message.starts_with("Loading acme/big-32b requires CPU offload"), "{}", plan.message);
            assert_eq!(plan.body["estimate_s"], 7200, "the whole body is kept for the record");
        }
        other => panic!("a 409 slow_plan_consent_required must come back as ApiError::SlowPlan, got {other:?}"),
    }
}

#[test]
fn a_409_that_is_not_the_slow_plan_one_stays_a_refusal() {
    let (url, _sent) = serve(|s| {
        let body = json!({"error": {"message": "busy", "type": "conflict"}}).to_string();
        s.write_all(format!("HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });
    assert!(matches!(complete(&url, None).0, Err(ApiError::Refused { status: 409, .. })));
}

#[test]
fn the_consent_header_is_sent_only_when_the_request_carries_the_consent() {
    for accept_slow in [false, true] {
        let (url, sent) = serve(|s| s.write_all(sse(&[chunk(json!({"content": "ok"}), json!("stop"))]).as_bytes()).unwrap());
        let transport = HttpTransport::new(&url, None, quick()).unwrap();
        let asked = Request { accept_slow, ..request() };
        transport.complete(&asked, &mut |_| {}, &Cancel::new()).unwrap();
        let (head, body) = sent.recv().unwrap();
        assert_eq!(head.to_ascii_lowercase().contains("x-neurobrix-accept-slow: 1\r\n"), accept_slow, "{head}");
        assert!(body.get("accept_slow").is_none(), "the consent travels in the header; the OpenAI body stays as it is");
    }
}

#[test]
fn the_estimate_is_shown_as_the_server_gives_it_and_never_made_up() {
    let plan = |estimate: Value| {
        let mut body = json!({"error": "slow_plan_consent_required", "model": "acme/big-32b", "strategy": "full_cpu"});
        body.as_object_mut().unwrap().extend(estimate.as_object().unwrap().clone());
        SlowPlan::from_body(body).unwrap()
    };
    let bound = plan(json!({"estimate_s": null, "estimate_display": "at least ~1h 30m", "estimate_rate": null}));
    assert_eq!(bound.estimate_display, "at least ~1h 30m", "an 'at least' bound is kept word for word");
    let unknown = plan(json!({"estimate_s": null, "estimate_display": "unknown", "estimate_rate": null}));
    assert_eq!(unknown.estimate_display, "unknown");
    let no_display = plan(json!({"estimate_s": 5400, "estimate_rate": {"value": 0.4, "unit": "tok/s"}}));
    assert_eq!(no_display.estimate_display, "unknown", "no figure of nibux's own from estimate_s or the rate");
    assert_eq!(no_display.strategy_label, "full_cpu");
    assert!(no_display.message.contains("(no estimate from the server)"), "{}", no_display.message);
}

#[test]
fn the_plan_names_the_engines_strategy_when_its_label_does_not_and_an_unknown_estimate_is_said_as_none() {
    let plan = |strategy: &str, label: &str, estimate: &str| SlowPlan::from_body(json!({"error": "slow_plan_consent_required",
        "model": "m", "strategy": strategy, "strategy_label": label, "estimate_display": estimate})).unwrap();
    let streamed = "CPU offload (weights streamed from system RAM)";
    let zero3 = plan("zero3", streamed, "unknown");
    assert_eq!(zero3.plan_words(), format!("{streamed}, engine strategy zero3"), "the label alone hides which offload it is");
    assert_eq!(zero3.estimate_words(), "no estimate from the server", "never 'estimated unknown'");
    let offload = plan("cpu_offload", streamed, "~2h 00m (~0.4 tok/s)");
    assert_eq!(offload.plan_words(), streamed, "the label already names it");
    assert_eq!(offload.estimate_words(), "estimated ~2h 00m (~0.4 tok/s)");
    assert_eq!(plan("full_cpu", "full_cpu", "at least ~1h 30m").estimate_words(), "estimated at least ~1h 30m");
    assert_eq!(plan("full_cpu", "full_cpu", "Unknown").plan_words(), "full_cpu", "a label that is the strategy is said once");
}
