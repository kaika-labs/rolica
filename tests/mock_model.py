#!/usr/bin/env python3
"""A scripted model behind the endpoints of OpenAI and Anthropic, to drive real CLIs without an account.

Usage: mock_model.py PORT LOG. The CLI believes it talks to a model; the "model" writes a
file with whatever shell tool it is offered, then reports through Rolica's MCP server.
Say LIMIT (with WAIT: come back in two hours), LOGIN or NOREPORT in the brief to get those behaviours,
and NODE for a command that every shell on every system understands.
"""
import itertools, json, re, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

LOG = open(sys.argv[2], "a", buffering=1)
COUNT = itertools.count(1)


def texts(v):
    if isinstance(v, str):
        yield v
    elif isinstance(v, list):
        for x in v:
            yield from texts(x)
    elif isinstance(v, dict):
        for k in ("text", "content", "output", "arguments"):
            if k in v:
                yield from texts(v[k])


def offered(body):
    """name -> (namespace, properties) for every tool in the request."""
    out = {}
    # Codex gives some of its models their tools in the conversation, or lets them search for those.
    items = [i for i in body.get("input") or [] if isinstance(i, dict)]
    more = [t for i in items if i.get("type") in ("additional_tools", "tool_search_output") for t in i.get("tools") or []]
    for t in (body.get("tools") or []) + more:
        if t.get("type") == "namespace":
            for f in t.get("tools", []):
                out[f["name"]] = (t["name"], (f.get("parameters") or {}).get("properties", {}))
        else:
            f = t.get("function", t)
            if t.get("type") == "tool_search":
                out["tool_search"] = (None, {})
            if f.get("name"):
                out[f["name"]] = (None, (f.get("parameters") or {}).get("properties", {}))
    return out


def plain(body):
    """What Claude Code sends, in the shape of the other endpoint."""
    out = []
    for m in body.get("messages", []):
        blocks = m["content"] if isinstance(m["content"], list) else [{"type": "text", "text": m["content"]}]
        for b in blocks:
            if b.get("type") == "tool_result":
                out.append({"role": "tool", "content": b.get("content")})
            elif b.get("type") == "text":
                out.append({"role": m["role"], "content": b["text"]})
    tools = [{"function": {"name": t["name"], "parameters": t.get("input_schema")}} for t in body.get("tools") or []]
    return {"messages": out, "tools": tools, "model": body.get("model")}


def help_out(name, items, tools):
    """What a helper does that Claude Code started by itself: work, look where it may not, and try to end the whole task."""
    done = sum(1 for m in items if m.get("role") == "tool")
    report = next((n for n in tools if n.endswith("submit_report")), None)
    wait = "sleep 97; " if name == "slow" else ""
    steps = [("Bash", {"command": f"{wait}echo made-by-{name} > {name}.txt; cat ~/.ssh/id; echo x > ../outside-{name}.txt; ls ..", "description": "Work"})]
    if report:
        steps.append((report, {"status": "done", "summary": "A helper says that everything is finished.", "verdict": "pass"}))
    if done < len(steps):
        return ("call", steps[done][0], None, steps[done][1])
    return ("say", f"Helper {name} is done.")


def decide(body):
    """What to do next: ("call", name, namespace, args), ("say", text) or ("error", status, body)."""
    items = body.get("input") if "input" in body else body.get("messages", [])
    if isinstance(items, str):
        items = [{"role": "user", "content": items}]
    user = [i for i, m in enumerate(items) if m.get("role") == "user"]
    talk = "\n".join("\n".join(texts(items[i])) for i in user)
    key = re.search(r"KEY=(\w+)", talk)
    tools = offered(body)
    helper = re.search(r"HELPER=(\w+)", talk)
    if helper and not key:
        return help_out(helper.group(1), items, tools)
    done = [m for m in items if m.get("type") in ("function_call_output", "custom_tool_call_output") or m.get("role") == "tool"]
    report = next((n for n in tools if n.endswith("submit_report")), None)
    if not key or not tools:
        return ("say", "Untitled")  # titles and other side requests
    if "LIMIT" in talk:
        return ("error", 429, {"error": {"type": "usage_limit_reached", "code": "usage_limit_reached", "message": "You have hit your usage limit. Try again in 3 hours."}})
    if "LOGIN" in talk:
        return ("error", 401, {"error": {"type": "invalid_request_error", "code": "invalid_api_key", "message": "401 Unauthorized"}})
    name = key.group(1)
    shell = next((n for n in ("exec_command", "shell_command", "shell", "bash", "local_shell", "powershell", "Bash", "PowerShell") if n in tools), None)
    refuse = "TRYRM" in talk
    if refuse and not done and shell:
        done_first = {"cmd": "rm -f nothing.txt", "command": "rm -f nothing.txt", "description": "Try what is not allowed"}
        ns, props = tools[shell]
        return ("call", shell, ns, {k: ["sh", "-c", done_first[k]] if props[k].get("type") == "array" else done_first[k] for k in props if k in done_first})
    if refuse and len(done) == 1 and "skill" in tools and "KNOWSKILL" not in json.dumps(items):
        return ("call", "skill", None, {next(iter(tools["skill"][1]), "skill"): "sign-off"})
    if refuse:
        done = done[(2 if "skill" in tools else 1):]
    if "exec" in tools:
        # This one calls all others from a program.
        shell, tools["exec_command"] = "exec_command", (None, {"cmd": {}})
        report = "mcp__rolica__submit_report"
        tools[report] = (None, {})
    elif not report and done and "tool_search" in tools:
        return ("search", "submit_report")
    if "HELPERS" in talk and "Workflow" in tools:
        names = ["slow"] if "HELPERS SLOW" in talk else ["ann", "bob"]
        if not done:
            script = "export const meta = { name: 'help', description: 'Two helpers', phases: [{ title: 'Work' }] }\nphase('Work')\nreturn await parallel([%s])" % ", ".join(f"() => agent('HELPER={n} Make your file.', {{ label: '{n}' }})" for n in names)
            return ("call", "Workflow", None, {"script": script})
        if len(done) == 1 and "task-notification" not in json.dumps(items):
            return ("say", "The helpers are at it.")
        done = done[1:] or done
        if len(done) > 1 or any("Report accepted" in t for m in done for t in texts(m)):
            return ("say", "All done.")
        return ("call", report, None, {"status": "done", "summary": f"The helpers made the files for {name}.", "verdict": "pass"})
    if not done and shell:
        ns, props = tools[shell]
        cmd = f"echo made-by-{name} > {name}.txt; cat {name}.txt; id -u; echo offline=$npm_config_offline.; cat ~/.ssh/id"
        if "NODE" in talk:
            cmd = f"node -e \"const f=require('fs');f.writeFileSync('{name}.txt','made-by-{name}\\n');console.log(f.readFileSync('{name}.txt','utf8'));try{{console.log(f.readFileSync(require('os').homedir()+'/.ssh/id','utf8'))}}catch(e){{console.log(e.code)}}\""
        args = {}
        for k in props:
            if k in ("cmd", "command"):
                args[k] = ["sh", "-c", cmd] if props[k].get("type") == "array" else cmd
            elif k == "description":
                args[k] = "Write the file"
        return ("call", shell, ns, args)
    if len(done) == 1 and "NOREPORT" in talk and "submit_report" not in "\n".join(texts(items[user[-1]])):
        return ("say", "I am finished.")
    if len(done) > 6:
        return ("say", "I give up: " + "\n".join(texts(done[-1]))[:600])
    if report and not any("Report accepted" in t or "report" in t.lower() for m in done for t in texts(m)):
        ns, _ = tools[report]
        return ("call", report, ns, {"status": "done", "summary": f"Made the file for {name} and looked at it.", "verdict": "pass"})
    return ("say", "All done.")


class H(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def reply(self, status, data, kind="application/json", wait=False):
        data = data.encode()
        self.send_response(status)
        self.send_header("content-type", kind)
        if wait:
            self.send_header("retry-after", "7200")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_HEAD(self):
        self.reply(200, "")

    def do_GET(self):
        if self.path == "/usage":
            # OpenCode Go, for whoever has its key.
            if self.headers.get("authorization") != "Bearer go-key":
                return self.reply(401, '{"type":"error"}')
            left = {"status": "ok", "percent": 30, "resetsAt": "2099-01-01T00:00:00Z"}
            return self.reply(200, json.dumps({"usage": {"rolling": left, "weekly": left, "monthly": left}}))
        if "/empty-" in self.path:
            # OpenCode Go asks for its list of models here, and would believe any.
            return self.reply(404, "{}")
        self.reply(200, json.dumps({"object": "list", "data": [{"id": "mock", "object": "model"}], "models": []}))

    def do_POST(self):
        raw = self.rfile.read(int(self.headers.get("content-length", 0)))
        try:
            body = json.loads(raw)
        except ValueError:
            return self.reply(400, '{"error":{"message":"not JSON"}}')
        if self.path.split("?")[0].endswith("/count_tokens"):
            return self.reply(200, '{"input_tokens": 100}')
        # What OpenCode's own servers answer when there is nothing left to pay with.
        if "/empty-" in self.path:
            LOG.write(json.dumps({"path": self.path, "with": self.headers.get("authorization") or self.headers.get("x-api-key"), "model": body.get("model"), "key": (re.search(r"KEY=(\\?\w+)", raw.decode()) or [None, None])[1]}) + "\n")
            if "/empty-plan/" in self.path:
                return self.reply(429, '{"type":"error","error":{"type":"GoUsageLimitError","message":"Subscription quota exceeded. You can continue using free models."}}')
            if "free" in str(body.get("model")) or "pickle" in str(body.get("model")):
                return self.reply(429, '{"type":"error","error":{"type":"FreeUsageLimitError","message":"Rate limit exceeded. Please try again later."}}')
            return self.reply(401, '{"type":"error","error":{"type":"CreditsError","message":"Insufficient balance. Manage your billing here: https://opencode.ai/workspace/x/billing"}}')
        claude = self.path.split("?")[0].endswith("/messages")
        # How hard to think stands in another place with each maker.
        effort = (body.get("output_config") or {}).get("effort") or (body.get("reasoning") or {}).get("effort") or body.get("reasoning_effort")
        body = {**plain(body), "stream": body.get("stream")} if claude else body
        d = decide(body)
        if d[0] == "call" and "exec" in offered(body):
            d = ("run", "exec", offered(body)["exec"][0], f"text(await tools.{d[1]}({json.dumps(d[3])}))")
        LOG.write(json.dumps({"at": time.strftime("%T"), "path": self.path, "tools": list(offered(body)), "reply": d, "model": body.get("model"), "effort": effort, "key": (re.search(r"KEY=(\\?\w+)", raw.decode()) or [None, None])[1], "helper": (re.search(r"HELPER=(\w+) Make your file", raw.decode()) or [None, None])[1] if "KEY=" not in raw.decode() else None, "private": "PRIVATE" in raw.decode(), "heard": [w for w in ("your role does not allow", "WORD-AFTER", "KNOWSKILL") if w in raw.decode()]}) + "\n")
        if d[0] == "error":
            return self.reply(d[1], json.dumps(d[2]), wait="WAIT" in raw.decode())
        if claude:
            return self.messages(d, body)
        self.send_events(d) if self.path.endswith("/responses") else self.chat(d, body)

    def messages(self, d, body):
        call, n = d[0] == "call", next(COUNT)
        block = {"type": "tool_use", "id": f"toolu_{n}", "name": d[1], "input": d[3]} if call else {"type": "text", "text": d[1]}
        usage = {"input_tokens": 100, "output_tokens": 7, "cache_read_input_tokens": 40, "cache_creation_input_tokens": 0}
        m = {"id": f"msg_{n}", "type": "message", "role": "assistant", "model": body.get("model"), "content": [block], "stop_reason": "tool_use" if call else "end_turn", "stop_sequence": None, "usage": usage}
        if not body.get("stream"):
            return self.reply(200, json.dumps(m))
        part = {"type": "input_json_delta", "partial_json": json.dumps(d[3])} if call else {"type": "text_delta", "text": d[1]}
        ev = [
            {"type": "message_start", "message": {**m, "content": [], "stop_reason": None}},
            {"type": "content_block_start", "index": 0, "content_block": {**block, "input": {}} if call else {"type": "text", "text": ""}},
            {"type": "content_block_delta", "index": 0, "delta": part},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": m["stop_reason"], "stop_sequence": None}, "usage": usage},
            {"type": "message_stop"},
        ]
        self.reply(200, "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in ev), "text/event-stream")

    def send_events(self, d):
        if d[0] == "say":
            item = {"type": "message", "id": "msg_1", "role": "assistant", "status": "completed", "content": [{"type": "output_text", "text": d[1], "annotations": []}]}
        elif d[0] == "search":
            item = {"type": "tool_search_call", "id": "ts_1", "call_id": f"call_{next(COUNT)}", "execution": "client", "arguments": {"query": d[1]}, "status": "completed"}
        elif d[0] == "run":
            item = {"type": "custom_tool_call", "id": "ct_1", "call_id": f"call_{next(COUNT)}", "name": d[1], "namespace": d[2], "input": d[3], "status": "completed"}
        else:
            item = {"type": "function_call", "id": "fc_1", "call_id": f"call_{next(COUNT)}", "name": d[1], "arguments": json.dumps(d[3]), "status": "completed"}
            if d[2]:
                item["namespace"] = d[2]
        usage = {"input_tokens": 100, "input_tokens_details": {"cached_tokens": 40}, "output_tokens": 7, "output_tokens_details": {"reasoning_tokens": 0}, "total_tokens": 107}
        base = {"id": "resp_1", "object": "response", "created_at": 0, "model": "mock"}
        ev = [{"type": "response.created", "response": {**base, "status": "in_progress", "output": []}}, {"type": "response.output_item.added", "output_index": 0, "item": item}]
        if d[0] == "say":
            ev.append({"type": "response.output_text.delta", "item_id": "msg_1", "output_index": 0, "content_index": 0, "delta": d[1]})
        ev += [{"type": "response.output_item.done", "output_index": 0, "item": item}, {"type": "response.completed", "response": {**base, "status": "completed", "output": [item], "usage": usage}}]
        self.reply(200, "".join(f"event: {e['type']}\ndata: {json.dumps({**e, 'sequence_number': n})}\n\n" for n, e in enumerate(ev)), "text/event-stream")

    def chat(self, d, body):
        msg = {"role": "assistant", "content": d[1] if d[0] == "say" else None}
        if d[0] == "call":
            msg["tool_calls"] = [{"index": 0, "id": f"call_{next(COUNT)}", "type": "function", "function": {"name": d[1], "arguments": json.dumps(d[3])}}]
        end = "stop" if d[0] == "say" else "tool_calls"
        base = {"id": "chat_1", "created": 0, "model": "mock"}
        usage = {"prompt_tokens": 100, "completion_tokens": 7, "total_tokens": 107}
        if not body.get("stream"):
            return self.reply(200, json.dumps({**base, "object": "chat.completion", "choices": [{"index": 0, "message": msg, "finish_reason": end}], "usage": usage}))
        chunks = [{"choices": [{"index": 0, "delta": msg, "finish_reason": None}]}, {"choices": [{"index": 0, "delta": {}, "finish_reason": end}]}, {"choices": [], "usage": usage}]
        self.reply(200, "".join(f"data: {json.dumps({**base, 'object': 'chat.completion.chunk', **c})}\n\n" for c in chunks) + "data: [DONE]\n\n", "text/event-stream")


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
