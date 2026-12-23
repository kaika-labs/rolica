# Rolica

Rolica điều phối nhiều agent lập trình chạy song song, mỗi agent một vai trò, trên nhiều CLI khác nhau và trên bất kỳ repo Git nào. Bạn nói chuyện với leader, duyệt kế hoạch một lần, rồi review kết quả. Phần còn lại đội tự làm.

```
bạn ─► leader ─► kế hoạch ─► [bạn duyệt] ─► analyzer / dev / doc … song song
                                              │
                                   qa · tqa · verifier (trả lại thì sửa tiếp)
                                              │
                          gộp + chạy kiểm tra ─► [bạn review] ─► merge vào main
```

## Cài đặt

Cần Linux có Landlock (kernel 5.13 trở lên, nên dùng 6.12 trở lên), Git, Rust 1.90 trở lên và Node 22 trở lên để build.

```bash
./build.sh
```

Lệnh này build giao diện, build bản release, rồi cài `rolica` vào `~/.local/bin` và menu ứng dụng. Sau đó kiểm tra máy:

```bash
rolica doctor
rolica restore   # lấy lại dữ liệu từ bản sao lưu gần nhất
```

## Đăng nhập các CLI

Rolica dùng đúng tài khoản bạn đã đăng nhập trong từng CLI. Nó không đọc, không lưu và không chuyển token.

| CLI | Cài | Đăng nhập |
|---|---|---|
| Claude Code | `npm install -g @anthropic-ai/claude-code` | `claude auth login` |
| Codex | `npm install -g @openai/codex` | `codex login` |
| OpenCode | `npm install -g opencode-ai` | `opencode auth login` |
| GitHub Copilot | `npm install -g @github/copilot` | `rolica login copilot` |
| Antigravity | theo trang chủ Antigravity | `rolica login agy` |

Antigravity mặc định chỉ đọc và review. `rolica doctor` cho biết CLI nào còn thiếu gì.

`rolica login <cli>` chạy lệnh đăng nhập gốc của CLI đó trong cùng sandbox với agent. Copilot và Antigravity cần cách này vì bình thường chúng cất đăng nhập trong keyring của hệ thống, nơi agent không được phép mở. Khi không mở được keyring, CLI tự lưu đăng nhập thành tệp trong thư mục riêng của nó.

## Dùng

```bash
cd ~/duong/dan/du-an
```

```bash
rolica add
```

```bash
rolica
```

1. Nhắn cho leader điều bạn muốn làm.
2. Leader đọc dự án rồi gửi kế hoạch. Bạn duyệt, hoặc nói điều cần đổi.
3. Đội tự chạy. Bấm vào một việc trên sơ đồ để xem agent đang làm gì.
4. Khi xong, bạn đọc diff, ghi góp ý theo từng dòng rồi gửi lại, hoặc merge vào nhánh chính.

Khi một CLI hết hạn mức giữa chừng, việc đang làm được chuyển cho CLI khác còn hạn mức, cùng vai trò, kèm ghi chú bàn giao. Nếu không còn CLI nào, việc chờ đến lúc hạn mức mở lại.

### Dùng Claude Code của bạn làm leader

```bash
claude mcp add --scope user rolica -- rolica mcp
```

Rồi trong thư mục dự án, nói với Claude Code: "dẫn dắt dự án này bằng Rolica". Duyệt kế hoạch và merge vẫn chỉ làm được trên giao diện Rolica.

## Tuỳ chỉnh

Mọi thứ nằm trong `~/.config/rolica/`:

| Tệp | Nội dung |
|---|---|
| `config.toml` | Số agent, model, giới hạn, quyền của từng CLI |
| `roles/<tên>.md` | Vai trò riêng, hoặc bản thay cho vai trò có sẵn |
| `skills/<tên>/SKILL.md` | Skill gắn cho vai trò |
| `mcps.toml` | MCP server gắn cho vai trò |
| `context.md` | Quy tắc chung cho mọi dự án |

Sửa `config.toml` xong thì chạy `rolica stop` rồi `rolica`. Các tệp khác có hiệu lực ngay.

**Vai trò có sẵn:** analyzer, architect, dev, qa, tqa (Technical QA), verifier, doc-writer, context-keeper và leader. Leader tạo được vai trò mới khi cần. Vai trò đó ở dạng nháp, và Rolica hỏi bạn có giữ lại không sau khi nhiệm vụ được merge.

Ví dụ một vai trò:

```markdown
+++
name = "security-reviewer"
title = "Security reviewer"
description = "Reviews changes that touch authentication, input handling or secrets."
access = "verify"          # read | verify | write
gate = true                # kết luận đạt hoặc trả lại
harnesses = ["codex"]      # thứ tự ưu tiên, bỏ trống là CLI nào cũng được
skills = ["threat-model"]
mcps = ["semgrep"]
+++

## Mission
…
## Method
…
## Quality bar
…
## Limits
…
```

Ví dụ `mcps.toml`:

```toml
[semgrep]
command = "semgrep"
args = ["mcp"]
```

**Cho Antigravity viết code** khi Claude hết hạn mức:

```toml
[harness.agy]
max_access = "write"
```

**Biến môi trường riêng cho một CLI.** Rolica không chuyển cho agent những biến trông giống khoá hay token. CLI nào cần thì khai báo rõ:

```toml
[harness.copilot.env]
COPILOT_MODEL = "tên-model"
```

## Ngữ cảnh dự án

Agent ghi lại điều học được về dự án. Cuối mỗi nhiệm vụ, context-keeper đối chiếu với code rồi viết vào `.rolica/context/` trong repo: tổng quan, kiến trúc, quy ước, quyết định, điểm dễ vấp. Phần này đi cùng diff nên bạn cũng review nó. Ghi chú nào có nguồn đã đổi trong Git thì được đánh dấu là cũ.

## An toàn

- Agent chạy trong sandbox của kernel. Chúng chỉ ghi được vào bản làm việc riêng, cache gói và thư mục của chính CLI đó.
- Chúng không đọc được khoá SSH, keyring, trình duyệt, `.env` trong thư mục dự án của bạn, hay dữ liệu của Rolica.
- Chỉ bạn duyệt, merge và trả lời câu hỏi được. Agent và leader không có quyền đó.
- Merge đúng commit bạn đã xem. Nếu nhánh chính vừa đổi, Rolica gộp, kiểm tra lại rồi mời bạn duyệt lần nữa.

**Submodule:** agent đọc và build được với code trong submodule mà bạn đã tải về, nhưng thay đổi bên trong đó không được giữ.

**Giới hạn cần biết:** sandbox không chặn mạng, vì CLI cần mạng để chạy. Agent cũng ghi được vào thư mục của chính CLI nó dùng, vì CLI phải tự làm mới đăng nhập. Rolica báo cho bạn nếu cấu hình CLI thay đổi trong lúc agent chạy. Đừng dùng Rolica với repo mà bạn không tin.

Chi tiết thiết kế nằm ở [docs/design.md](docs/design.md).

## Phát triển

```bash
cargo test
```

Hai bài test nặng chỉ chạy khi gọi tên. Bài đầu cho 24 agent chạy cùng lúc. Bài sau chạy Codex, OpenCode và Copilot thật với một mô hình giả trên máy, không cần tài khoản; `ROLICA_TEST_CLIS` là thư mục chứa các CLI đó.

```bash
cargo test --release --test e2e load -- --ignored --nocapture
```

```bash
ROLICA_TEST_CLIS=~/clis/node_modules/.bin cargo test --test e2e real_clis -- --ignored --nocapture
```

Bộ test chạy cả nhiệm vụ trọn vẹn với sandbox và Git thật, dùng agent giả nên không tốn hạn mức. Bản debug đọc giao diện từ `ui/dist` trên đĩa: sửa UI xong chỉ cần `npm run build` trong `ui/` và tải lại trang.
