# Rolica

Một đội AI làm việc trên máy của bạn. Bạn nói điều mình cần, trưởng nhóm chọn người và lập kế hoạch, bạn đồng ý một lần, đội tự làm và tự kiểm tra, rồi bạn xem kết quả.

Việc gì cũng được: viết bài, tra cứu, phân tích bảng tính, sắp xếp thư mục, dịch, và lập trình.

```
bạn ─► trưởng nhóm ─► kế hoạch ─► [bạn đồng ý] ─► nhiều agent làm song song
                                                        │
                                          người soát (chưa đạt thì sửa tiếp)
                                                        │
                                      gộp + kiểm tra ─► [bạn xem] ─► nhận kết quả
```

Mỗi agent là một CLI chính chủ, chạy bằng tài khoản của bạn: **Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity**. Một đội có thể dùng cùng một CLI hoặc trộn nhiều CLI.

## Cài

Linux và macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
```

Windows, trong PowerShell:

```powershell
irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex
```

Hai lệnh này cần kho mã ở chế độ công khai và đã có bản phát hành. Khi chưa có, hãy build từ mã nguồn (cần Git, Rust 1.90 trở lên, Node 22 trở lên):

```bash
./build.sh
```

## Chuẩn bị máy

Mở `rolica`. Lần đầu, giao diện dẫn bạn qua ba bước: cài những thứ còn thiếu, đăng nhập, bắt đầu. Làm trong terminal cũng được:

```bash
rolica setup
```

- Rolica tải CLI từ chính nhà phát hành, đối chiếu mã kiểm tra họ công bố, và không chạy bản lạ hay bản đã bị sửa.
- Bạn đăng nhập trong chương trình gốc của từng hãng, bằng nút **Đăng nhập** trong mục *Tài khoản AI* hoặc bằng lệnh, ví dụ `rolica login claude`. Rolica không bao giờ hỏi mật khẩu của bạn.
- Đăng nhập đó được mã hoá trên máy này, không nằm trong tệp đọc được. Khoá mở nằm trong kho mật khẩu của hệ điều hành.
- Nếu bạn đã đăng nhập một CLI từ trước, đội vẫn dùng được. Hãy đăng nhập lại một lần qua Rolica để nó cũng được mã hoá.

## Dùng

1. Mở `rolica` và nhắn điều bạn cần, như nhắn cho một người.
2. Đọc kế hoạch. Bấm **Đồng ý, bắt đầu**, hoặc nói điều muốn đổi.
3. Đội tự làm. Bấm vào một việc trên sơ đồ để xem agent đang làm gì.
4. Xem kết quả, góp ý nếu cần, rồi nhận. Đã nhận vẫn hoàn tác được.

**Không cần dự án.** Việc chung nằm ở `~/Rolica/Chung`. Khi muốn gom việc lại, hãy tạo dự án mới hoặc thêm một thư mục có sẵn. Thư mục đó không cần dùng Git. Một nhiệm vụ có thể làm trong nhiều dự án, và nhiều dự án chạy cùng lúc.

**Hết hạn mức giữa chừng** thì việc được chuyển cho CLI khác còn hạn mức, cùng vai trò, kèm ghi chú bàn giao. Nếu không còn CLI nào, việc chờ đến lúc hạn mức mở lại. Mục *Tài khoản AI* cho biết mỗi CLI còn bao nhiêu.

**Tài khoản có ít lượt** thì bật *Để dành tài khoản này* trong mục *Tài khoản AI*, hoặc `rolica settings set harness.codex.on_request true`. Rolica khi đó chỉ dùng nó cho việc ghi đích danh nó trong kế hoạch.

## Ngôn ngữ và cỡ chữ

Giao diện, thông báo và lệnh trong terminal có 12 thứ tiếng: Việt, Anh, Trung, Tây Ban Nha, Hindi, Pháp, Bồ Đào Nha, Nga, Nhật, Đức, Hàn, Indonesia. Mặc định là tiếng Việt.

Các agent làm việc với nhau bằng tiếng Anh vì như vậy tốn ít lượt nhất. Trưởng nhóm trả lời bạn bằng ngôn ngữ bạn chọn. Cạnh mỗi báo cáo, ghi chú có nút dịch; bật *Tự dịch những gì đội viết* trong *Cài đặt* thì mọi thứ được dịch sẵn.

*Cài đặt* cũng là nơi đổi cỡ chữ (70% đến 250%), phông chữ và nền sáng hay tối. Phông chữ chọn được trong bốn kiểu có sẵn hoặc mọi phông đã cài trên máy. Trong terminal: `rolica settings set text_size 140`, `rolica settings fonts`, `rolica settings set font "Noto Sans"`.

## Terminal

Rolica chạy trong bash, zsh, fish, nushell, tcsh, ksh, elvish, xonsh, PowerShell và cmd. Lúc cài, nó tự thêm mình vào PATH và thêm gợi ý lệnh cho các shell có trên máy.

Việc gì làm được trên giao diện cũng làm được bằng lệnh, và ngược lại. Mọi lệnh có `--help`, và `--json` để dùng trong tập lệnh.

| Lệnh | Việc |
|---|---|
| `rolica chat`, `rolica chat viết giúp tôi…` | Trò chuyện với trưởng nhóm ngay trong terminal |
| `rolica mission list`, `show`, `approve`, `diff`, `accept`, `changes`, `undo` | Theo dõi, duyệt, nhận kết quả |
| `rolica project new "Tên"`, `rolica project add <thư mục>` | Dự án |
| `rolica cli list`, `rolica login <cli>` | CLI, hạn mức còn lại, model; đăng nhập |
| `rolica role list`, `show`, `save`, `history`, `revert` | Vai trò |
| `rolica store search`, `add`, `list`, `set`, `try` | Kho skill, MCP server, plugin |
| `rolica hook save`, `list`, `test` | Việc tự chạy khi có sự kiện |
| `rolica settings show`, `rolica rules show` | Cài đặt, quy tắc chung |
| `rolica doctor` | Kiểm tra máy |

`last` thay cho mã của nhiệm vụ mới nhất, ví dụ `rolica mission show last`.

**Dùng Claude Code của bạn làm trưởng nhóm:**

```bash
claude mcp add --scope user rolica -- rolica mcp
```

Sau đó nói với Claude Code: "dẫn dắt dự án này bằng Rolica". Duyệt kế hoạch và nhận kết quả vẫn chỉ bạn làm được.

## Vai trò

Có sẵn 17 vai trò, từ người viết, nghiên cứu, phân tích dữ liệu, biên dịch, kiểm chứng đến lập trình và soát kỹ thuật.

Trưởng nhóm tạo thêm vai trò khi việc cần chuyên môn chưa ai có, và chọn cho vai trò đó CLI, model, skill, MCP server, plugin, công cụ. Vai trò được giữ lại để dùng lần sau. Sau một nhiệm vụ không suôn sẻ, trưởng nhóm rút kinh nghiệm và nâng cấp vai trò. Bản cũ luôn quay lại được.

**Muốn vai trò có thêm quyền thì phải được bạn đồng ý.** Trưởng nhóm không tự nới quyền được.

```markdown
+++
name = "tho-luc-bat"
title = "Nhà thơ lục bát"
description = "Viết thơ lục bát đúng luật. Không dùng cho văn xuôi hay dịch."
access = "write"            # read: chỉ xem | verify: chạy thử trong bản sao | write: được sửa
harnesses = ["claude"]      # thứ tự ưu tiên; bỏ trống là CLI nào cũng được
skills = ["ky-ten"]
mcps = ["notion"]
deny = ["shell(*)", "web"]  # không được dùng
paths = ["**/*.md"]         # chỉ được sửa các tệp này

[models]
claude = "haiku"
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

## Kho công cụ

Một kho chung cho mọi CLI. Nguồn nào cũng nhận: `chủ/kho/đường/dẫn` trên GitHub, địa chỉ Git, `npm:gói`, `pypi:gói`, địa chỉ MCP server trên web, tệp zip, thư mục trên máy, hoặc đoạn cấu hình JSON.

```bash
rolica store add npm:@playwright/mcp
```

Trước khi cài, Rolica cho bạn xem trong đó có gì và nó sẽ chạy gì. Khoá bạn điền được giữ riêng: agent dùng được công cụ nhưng không thấy khoá.

## Hook

Chạy một lệnh, gọi một địa chỉ web, hoặc nhắc agent một câu khi có sự kiện. Một hook có tác dụng với mọi CLI. Mã thoát 2 nghĩa là từ chối.

```bash
rolica hook save tool.before --name khong-xoa --tool 'shell(rm *)' --run "echo 'Không được xoá tệp' >&2; exit 2"
```

`rolica hook list` liệt kê 14 sự kiện: trước và sau mỗi lần dùng công cụ, trước khi giao việc, trước khi nhận kết quả, khi hết hạn mức, và các sự kiện khác.

## An toàn

- Agent làm trong bản sao riêng. Dự án của bạn chỉ đổi khi bạn nhận kết quả, và đổi đúng theo bản bạn đã xem.
- Chỉ bạn duyệt kế hoạch, nhận kết quả, trả lời câu hỏi và cho thêm quyền.
- Khi việc nằm ngay trong một thư mục trên máy, như dọn thư mục Tải về, kế hoạch ghi rõ thư mục đó. **Thay đổi ở đó là trực tiếp và Rolica không hoàn tác được.**

Hệ điều hành giới hạn agent đến đâu:

| | Chỉ ghi được trong bản sao | Không đọc được khoá, mật khẩu |
|---|---|---|
| Linux (kernel 5.13 trở lên) | có | có |
| macOS | có | có |
| Windows 10 trở lên | có | có |

`rolica doctor` cho biết máy bạn đang ở mức nào. Máy không giới hạn được thì đội không làm việc, trừ khi bạn tự bật `allow_unsandboxed`.

**Tình trạng kiểm thử:** mỗi thay đổi được chạy thử trên máy Linux, macOS và Windows thật, và trong container của 17 bản Linux khác nhau, từ Ubuntu 20.04 tới Arch và Alpine. Ở cả ba hệ, Rolica tự tải Claude Code, Codex, OpenCode và GitHub Copilot từ hãng rồi cho chúng làm trọn một nhiệm vụ trong giới hạn của hệ điều hành, với một model giả lập. Bằng tài khoản thật thì mới thử trên Linux: Claude Code, Codex, GitHub Copilot và Antigravity. Việc đăng nhập bằng tài khoản thật trên Windows và macOS chưa được thử.

**Cần biết:** Rolica không chặn mạng, vì CLI cần mạng để chạy. Agent ghi được vào thư mục của chính CLI nó dùng, vì CLI phải tự làm mới đăng nhập. Đừng dùng với mã nguồn mà bạn không tin.

Trên Windows còn ba điều nữa:

- Rolica chép Git sang chỗ riêng cho agent (khoảng 300 MB), để agent không đụng tới cửa sổ Git Bash bạn đang mở.
- Khi bạn cho một agent làm trực tiếp trong một thư mục, các agent khác đang chạy lúc đó cũng vào được thư mục ấy, cho tới khi việc xong.
- Agent thấy được tên các tệp nằm ngay trong thư mục dự án gốc, nhưng không đọc được nội dung.

## Tệp

Nằm trong `~/.config/rolica/` trên Linux; trên máy khác, `rolica doctor` in ra đường dẫn.

| Tệp | Nội dung |
|---|---|
| `config.toml` | Cài đặt |
| `roles/` | Vai trò của bạn, hoặc bản thay cho vai trò có sẵn |
| `skills/`, `mcps.toml`, `store.toml` | Kho công cụ |
| `hooks.toml` | Hook |
| `context.md` | Quy tắc chung cho mọi agent |

Đội ghi điều học được về mỗi dự án vào `.rolica/context/` trong dự án đó. Phần này cũng nằm trong kết quả bạn xem.

## Phát triển

```bash
cargo test
```

Bộ kiểm thử dùng agent giả nên không tốn hạn mức. `tests/everywhere.rs` là những gì phải đúng trên cả ba hệ điều hành; `tests/e2e.rs` thêm phần riêng của Linux. `tests/real.rs` làm việc với các CLI thật của hãng (tải vài trăm MB, nên chỉ chạy khi gọi), `tests/distros.sh` thử trên nhiều bản Linux, và `tests/windows.mjs` thử giới hạn trên Windows. `node tests/newcomer.mjs target/debug/rolica` đi trọn đường của một người mới trong Chrome thật và đo từng màn hình. Bản debug đọc giao diện từ `ui/dist` trên đĩa, nên sửa giao diện xong chỉ cần `npm run build` trong `ui/`.

Kiến trúc và các quy tắc khi sửa mã nằm ở [docs/design.md](docs/design.md).
