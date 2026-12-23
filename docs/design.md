# Thiết kế Rolica

Tài liệu này dành cho người sửa Rolica. Cách dùng nằm ở [README](../README.md).

## Hình dạng chung

Một binary Rust chạy nền, giữ trạng thái trong SQLite, và phục vụ giao diện Svelte ở `http://rolica.localhost:4747`. Mỗi agent là một tiến trình CLI thật.

| Phần | Tệp | Việc |
|---|---|---|
| Lịch chạy | `src/engine.rs` | Chọn việc, chọn CLI, chạy agent, xử lý kết quả, gộp code |
| Vòng đời nhiệm vụ | `src/mission.rs` | Kế hoạch, duyệt, kiểm tra cuối, review, merge, huỷ |
| Leader | `src/leader.rs` | Phiên leader tích hợp, hộp tin, bàn giao leader |
| Công cụ cho agent | `src/mcp.rs` | MCP server: báo cáo của agent và các lệnh của leader |
| CLI | `src/harness/` | Claude (stream-json), Codex (app-server), còn lại qua ACP |
| Sandbox | `src/sandbox.rs` | Landlock và seccomp |
| Git | `src/git.rs` | Worktree, gộp, merge |
| Vai trò, ngữ cảnh | `src/roles.rs`, `src/context.rs` | Thư viện vai trò, ghi chú dự án |
| HTTP | `src/api.rs` | API, WebSocket, kiểm tra quyền |

## Vòng đời

Nhiệm vụ: `awaiting_approval → running → wrapping_up → in_review → merging → merged`.
Có thể quay lại `running` từ `wrapping_up` và `in_review` khi có thêm việc. `rejected` và `cancelled` là kết thúc.

Việc: `pending → running → integrating → done`. Rẽ sang `blocked` khi agent không đi tiếp được, lúc đó leader quyết định.

- Mỗi việc ghi code có worktree và nhánh riêng. Rolica gộp phần mới nhất của nhiệm vụ vào đó, chạy lệnh kiểm tra, rồi mới gộp lên nhánh nhiệm vụ.
- Hai việc khai báo cùng tệp thì không chạy cùng lúc.
- Việc ghi code nào cũng phải có một bước kiểm tra phía sau. Bước kiểm tra ưu tiên CLI khác với CLI của người viết.
- Kết luận chỉ có giá trị cho bản code đã được đọc. Tác giả sửa xong thì kết luận cũ bị bỏ và bước kiểm tra chạy lại.

## Quy tắc khi sửa code

1. **Quyết định trạng thái phải giữ khoá `decide`**, và đọc lại trạng thái bên trong `db.update`. Mọi `await` đều là lúc người dùng có thể huỷ hoặc leader có thể thêm việc.
2. **Thao tác Git trên worktree chung phải giữ `repo_lock` của dự án.** Lấy `repo_lock` trước, `decide` sau. Không `await` khi đang giữ `decide`.
3. **Một lượt chạy còn trong `live` thì thư mục của việc đó còn đang được dùng.** Chỉ gỡ khỏi `live` khi đã xử lý xong kết quả.
4. **Engine không bị giam trong sandbox.** Vì vậy nó không được đi theo symlink hay tin tên tệp do agent tạo ra.
5. **Chỉ engine commit và merge.** Agent không ghi được vào `.git`.

Ba điều rút ra từ thử tải và thử CLI thật:

- **Gộp code phải công bằng.** Mỗi lần có việc gộp xong, các việc khác phải kiểm tra lại. Một việc thử nhanh hai lần, sau đó xếp hàng lấy khoá `landing` để không ai chen vào. Thứ tự khoá: `landing`, `repo_lock`, `decide`.
- **Không chờ đĩa khi đang giữ khoá cơ sở dữ liệu.** Một luồng riêng chuyển WAL vào tệp chính.
- **Các bản của cùng một CLI (ACP) khởi động lần lượt.** Hai OpenCode khởi động cùng lúc sẽ tranh nhau cơ sở dữ liệu và một bản chết. OpenCode khi hết hạn mức thì thử lại mãi, hoặc im lặng chờ hàng giờ, và chỉ nói điều đó trong log. Rolica đọc log ấy: 4 lần bị từ chối liên tiếp, hoặc im lặng một phút sau khi bị từ chối, được tính là hết hạn mức.

## Quyền

| Token | Ai giữ | Làm được |
|---|---|---|
| `User` | Giao diện, lệnh `rolica` | Mọi thứ, gồm duyệt, merge, trả lời |
| `Leader` | Leader tích hợp (một dự án) hoặc phiên bên ngoài | Lập kế hoạch, thêm việc, gửi review |
| `Worker` | Một lượt chạy | `submit_report` |

Giao diện đăng nhập bằng liên kết dùng một lần, sau đó dùng cookie `HttpOnly; SameSite=Strict`. Máy chủ chỉ nghe trên 127.0.0.1 và kiểm tra `Host` cùng `Origin`.

## Sandbox

Agent, lệnh kiểm tra và lệnh chuẩn bị đều chạy qua `rolica __sandbox`.

- **Ghi:** worktree của việc (nếu vai trò có quyền), thư mục tạm, cache gói, thư mục trạng thái của CLI đang dùng.
- **Ẩn:** các đường dẫn trong `hidden_paths`, dữ liệu và cấu hình của Rolica, bản checkout của người dùng (trừ `.git` chỉ đọc và thư mục dùng chung), thư mục của các CLI khác.
- **Unix socket:** bị chặn, để agent không tới được D-Bus, từ đó tới keyring và systemd. Landlock ABI 9 chặn theo đường dẫn. Kernel cũ hơn dùng bộ lọc seccomp cấm tạo socket `AF_UNIX` và cấm io_uring.
- **Không chặn:** mạng TCP.

Khi agent kết thúc, mọi tiến trình mang nhãn `ROLICA_RUN` của lượt đó bị dừng, kể cả tiến trình đã tách nhóm.

## Hết hạn mức

Mỗi adapter phân loại lỗi thành `Limited`, `Login` hoặc `Failed`. Với hai loại đầu, Rolica cho CLI đó nghỉ đến giờ mở lại, viết ghi chú bàn giao từ nhật ký (agent đã dừng không cần làm gì), rồi chạy tiếp trong cùng worktree bằng CLI khác. Lần chuyển này không tính là một lần thử hỏng. Danh sách `harnesses` của vai trò là thứ tự ưu tiên, không phải giới hạn.

## Kiểm thử

`tests/e2e.rs` chạy binary thật, sandbox thật và Git thật. Agent là `rolica __fake-agent`, một ACP agent làm theo kịch bản JSON (`src/fake.rs`). Lỗi nào từng gặp ở lịch chạy hay sandbox thì có một kịch bản ở đó.

## Chạy lâu ngày

- Trang nhận 30 nhiệm vụ gần nhất của mỗi dự án và mọi nhiệm vụ còn mở. Nút "Nhiệm vụ cũ hơn" tải thêm từng 30 cái, nên lượng tải lúc mở trang không tăng theo lịch sử.
- Nhật ký chi tiết của agent quá 60 ngày được xóa mỗi ngày, theo từng phần nhỏ để không chặn agent đang chạy.
- `ROLICA_SOAK=200 cargo test --release --test e2e soak -- --ignored --nocapture` chạy 200 nhiệm vụ liên tiếp và in bộ nhớ, đĩa, số tệp mở.

## Khi ổ đĩa đầy

- Ổ chứa dữ liệu Rolica hoặc ổ chứa dự án còn dưới `min_free_mb` (mặc định 500 MB) thì không giao thêm việc và không merge; người dùng được báo lý do.
- Lượt chạy kết thúc lúc đĩa đầy chờ đến khi ghi được rồi mới ghi kết quả. Việc quay lại hàng đợi và không tính là một lần thử hỏng.
- Mỗi nhịp, bộ điều phối tìm việc ghi là đang chạy mà không còn lượt chạy nào, rồi đưa về hàng đợi.
- Test `a_full_disk_only_delays_the_work` cần một ổ nhỏ riêng; lệnh chạy nằm trong chú thích của test.

## Git chỉ trong repo của dự án

Khi `.git` hỏng hoặc biến mất, Git tự tìm lên thư mục cha và có thể dùng một repo khác ở ngoài. Mọi lệnh Git của Rolica và của agent đều đặt `GIT_CEILING_DIRECTORIES` để chặn việc đó. Chỉ lúc thêm dự án mới được tìm lên trên.

## Sao lưu

Rolica chép CSDL sang `rolica.db.bak` sau khi chạy một phút, rồi mỗi giờ và mỗi lần dừng. Bản mới chỉ thay bản cũ sau khi được đọc lại và không hỏng. `rolica restore` dùng bản đó và giữ lại tệp hỏng; lệnh từ chối chạy khi máy chủ đang bật. Code nằm trong Git nên không phụ thuộc bản sao lưu này.

## Leader quên việc

Có lúc chỉ leader mới gỡ được: mọi việc còn lại đều bị vướng, hoặc lần kiểm tra cuối thất bại. Nếu khi đó không ai đang làm, không có tin chờ và không có câu hỏi cho người dùng, Rolica nhắc leader sau 10 giây, tối đa hai lần. Sau đó người dùng được báo một lần.

## Commit mới của nhánh chính

Nhiệm vụ tách nhánh lúc được duyệt. Khi leader cho chạy lại hoặc thêm việc, Rolica gộp các commit mới của nhánh chính vào trước, vì đó thường là thứ việc ấy đang chờ. Nếu xung đột thì bỏ qua, bước gộp cuối nhiệm vụ sẽ xử lý.

## Lệnh kiểm tra hỏng từ trước

Khi một lệnh kiểm tra thất bại, Rolica chạy lại đúng lệnh đó trên bản chưa có thay đổi của việc ấy. Nếu bản đó cũng thất bại thì lệnh đã hỏng từ trước: người dùng được báo một lần và màn hình review ghi "hỏng từ trước".

Lệnh đã hỏng vẫn được chạy cho từng việc. Rolica so các dòng báo lỗi của hai lần chạy, bỏ qua thời gian, số đếm và vị trí dòng (`src/checks.rs`):

- Không có dòng mới: việc được gộp.
- Mọi lỗi cũ còn nguyên và có thêm dòng mới: việc bị trả lại, kèm đúng các dòng mới.
- Lỗi cũ mất bớt mà lỗi khác xuất hiện, hoặc lệnh không in dòng báo lỗi nào để so: máy không tự phân định được. Việc được gộp, và agent kiểm tra của việc đó nhận riêng mục "Judge these checks": phải mở bản cũ ra so, tìm ra lỗi do đâu, rồi trả lại nếu do việc mới gây ra. Màn hình review ghi "có lỗi mới" hoặc "không so được".

Quá 2000 dòng lỗi khác nhau cũng tính là không so được.

Trong lúc xem bản cũ, thư mục làm việc ở trạng thái tách rời, nhánh vẫn trỏ vào phần đã làm. Rolica bị tắt giữa chừng cũng không mất việc.

Đầu ra của lệnh kiểm tra chỉ giữ đoạn cuối, và tiến trình nền mà nó để lại bị dừng sau một giây.

## Đĩa chậm

Ghi CSDL có thể phải chờ đĩa vài trăm mili giây, đo được trên ổ quay có mã hoá eCryptfs; khi ghi dồn dập có lúc tới hàng chục giây. Vì vậy:

- Đọc dùng kết nối riêng, và mọi lệnh ghi đi qua `db::blocking` để luồng xử lý sự kiện không bị giữ lại.
- Lời nói và hoạt động của agent được gộp ghi mỗi giây một lần (`log`, `update_soon`). Trang vẫn nhận tin ngay. Tắt đột ngột mất nhiều nhất một giây nhật ký; trạng thái việc và quyết định luôn được ghi ngay, kèm mọi thứ đang chờ trước nó.
- Tệp WAL được thu lại khi vượt 16 MB, kể cả khi luôn có agent chạy.
- `rolica up` chờ khởi động tới ba phút và báo khi đĩa chậm.

## Gộp thất bại nhất thời

Khi việc đã báo cáo xong mà Git lỗi lúc gộp (khoá, đĩa), Rolica chờ năm giây rồi gộp lại, không tốn thêm lượt agent. Nếu vẫn lỗi, agent tiếp theo được báo rõ việc đã xong và chỉ vướng ở bước gộp.

## Tắt đột ngột

Rolica hoặc máy có thể tắt giữa lúc Git đang ghi. Khi khởi động lại, trước khi giao việc, Rolica:

- xoá tệp khoá Git còn sót trong thư mục làm việc và nhánh `rolica/` của mình (chờ ba giây để Git còn chạy kịp xong), không đụng tới khoá của kho người dùng;
- dựng lại chỉ mục Git bị hỏng, giữ nguyên tệp;
- đưa thư mục chung của nhiệm vụ về đúng bản đã commit, vì phần khác biệt chỉ có thể là một lần gộp dở;
- với việc đã commit xong (`Task.committed`), lấy lại tệp từ commit đó.
