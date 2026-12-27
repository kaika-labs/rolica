# Rolica

[English](README.md) · **Tiếng Việt**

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

**[Hướng dẫn đầy đủ](docs/guide.vi.md)** giải thích mọi tính năng, trên giao diện và trong terminal.

## Làm được gì

- **Làm ở đâu cũng được.** Trong dự án, trong thư mục thường, hoặc không cần dự án. Một nhiệm vụ có thể trải trên nhiều dự án, và nhiều nhiệm vụ chạy cùng lúc.
- **Mỗi việc một cuộc trò chuyện.** Nhiều cuộc chạy song song trong một dự án. Ghim, đổi tên, tách bản sao, tìm, cất đi, và gửi kèm tệp.
- **Vai trò ngày càng tốt hơn.** Có sẵn 17 vai trò. Trưởng nhóm tạo thêm khi việc cần, và nâng cấp chúng sau một nhiệm vụ không suôn sẻ.
- **Hết hạn mức vẫn làm tiếp.** Việc được chuyển cho CLI khác, cùng vai trò, kèm ghi chú bàn giao.
- **Một kho công cụ cho mọi CLI.** Cài skill, MCP server, plugin một lần, từ GitHub, npm, PyPI, web hoặc ổ đĩa.
- **Hook.** Chạy lệnh, gọi một địa chỉ web hoặc nhắc agent khi có sự kiện.
- **Bạn là người quyết định.** Agent làm trong bản sao riêng. Chỉ bạn duyệt kế hoạch, nhận kết quả và cho thêm quyền.
- **Đăng nhập được mã hoá.** Đăng nhập làm qua Rolica được giữ ở dạng mã hoá trên máy bạn.
- **Giao diện và terminal như nhau.** Bên này làm được gì thì bên kia cũng làm được. 12 ngôn ngữ, chỉnh được cỡ chữ và phông chữ.

## Cài

Linux và macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/kaika-labs/rolica/main/install.sh | sh
```

Windows, trong PowerShell:

```powershell
irm https://raw.githubusercontent.com/kaika-labs/rolica/main/install.ps1 | iex
```

Không cần quyền quản trị. Tập lệnh đối chiếu tệp tải về với mã kiểm tra.

Cũng có thể tự tải tệp cho hệ của bạn từ [trang phát hành](https://github.com/kaika-labs/rolica/releases/latest):

| Hệ | Tệp |
|---|---|
| Linux, Intel/AMD | `rolica-x86_64-unknown-linux-musl.tar.gz` |
| Linux, ARM | `rolica-aarch64-unknown-linux-musl.tar.gz` |
| macOS, chip Apple | `rolica-aarch64-apple-darwin.tar.gz` |
| macOS, Intel | `rolica-x86_64-apple-darwin.tar.gz` |
| Windows, Intel/AMD | `rolica-x86_64-pc-windows-msvc.zip` |
| Windows, ARM | `rolica-aarch64-pc-windows-msvc.zip` |

Giải nén rồi chạy `./rolica install` (trên Windows là `.\rolica.exe install`). Chương trình chưa có chữ ký của Apple hay Microsoft, nên bản tải bằng trình duyệt có thể bị hệ điều hành cảnh báo.

Muốn cập nhật thì bấm *Cập nhật lên …* trong cửa sổ, gõ `rolica update`, hoặc chạy lại lệnh cài. Nếu bản mới không khởi động được, bản cũ tự trở lại cùng dữ liệu. Muốn gỡ thì bấm *Cài đặt › Gỡ…* hoặc gõ `rolica uninstall`; bạn chọn giữ hay xoá dữ liệu. Xem thêm trong [hướng dẫn](docs/guide.vi.md#tệp-sao-lưu-cập-nhật-gỡ-bỏ).

Muốn tự build thì cần Git, Rust 1.90 trở lên và Node 22 trở lên:

```bash
./build.sh
```

## Bắt đầu

1. Mở **Rolica** từ danh sách ứng dụng, hoặc gõ `rolica`.
2. Giao diện cài những thứ còn thiếu và cho bạn đăng nhập. Trong terminal, `rolica setup` làm việc tương tự.
3. Viết điều bạn cần, như nhắn cho một người giúp việc.
4. Đọc kế hoạch rồi bấm **Đồng ý, bắt đầu**.
5. Xem kết quả, nhờ sửa nếu cần, rồi bấm **Nhận kết quả**. Đã nhận vẫn hoàn tác được.

Giao diện mặc định là tiếng Việt. Đổi ngôn ngữ trong *Cài đặt*.

## An toàn

- Agent làm trong bản sao riêng. Dự án của bạn chỉ đổi khi bạn nhận kết quả, và đổi đúng theo bản bạn đã xem.
- Khi việc nằm ngay trong một thư mục trên máy, như dọn thư mục Tải về, kế hoạch ghi rõ thư mục đó. **Thay đổi ở đó là trực tiếp và Rolica không hoàn tác được.**
- Hệ điều hành giới hạn agent: chỉ ghi được trong bản sao của mình, không đọc được khoá và mật khẩu của bạn. Điều này áp dụng cho Linux (kernel 5.13 trở lên), macOS, và Windows 10 trở lên. `rolica doctor` cho biết máy bạn làm được đến đâu. Máy không giới hạn được thì đội không làm việc, trừ khi bạn tự cho phép.
- Rolica không chặn mạng, vì CLI cần mạng để chạy, và agent ghi được vào thư mục của chính CLI nó dùng. Đừng dùng với mã nguồn mà bạn không tin.

Xem thêm ở mục [An toàn](docs/guide.vi.md#an-toàn).

## Đã kiểm thử những gì

Các thay đổi được thử trên máy Linux, macOS, Windows và trong container của 17 bản Linux, từ Ubuntu 20.04 tới Arch và Alpine. Ở cả ba hệ, Rolica tự tải Claude Code, Codex, OpenCode và GitHub Copilot từ hãng rồi cho chúng làm trọn một nhiệm vụ với một model giả lập.

Việc cài, cập nhật khi Rolica đang chạy, gỡ và cài lại được thử trên cả ba hệ. Việc tự quay về bản cũ khi cập nhật hỏng mới được thử trên Linux.

Bằng tài khoản thật thì mới thử trên Linux: Claude Code, Codex, GitHub Copilot và Antigravity. Việc đăng nhập bằng tài khoản thật trên Windows và macOS chưa được thử. Bộ thử cho Windows chạy trên Windows Server 2025, không phải Windows 10 hay 11.

## Phát triển

```bash
cargo test
```

Bộ kiểm thử dùng agent giả nên không tốn hạn mức. Giao diện nằm trong `ui/`; bản debug đọc từ `ui/dist`, nên sửa xong chỉ cần `npm run build` ở đó. Kiến trúc, quy tắc sửa mã và các bộ kiểm thử nằm ở [docs/design.md](docs/design.md).

## Giấy phép

[MIT](LICENSE)
