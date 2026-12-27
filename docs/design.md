# Thiết kế Rolica

Tài liệu này dành cho người sửa Rolica. Cách dùng nằm ở [hướng dẫn](guide.vi.md) ([English](guide.md)).

## Hình dạng chung

Một binary Rust chạy nền, giữ trạng thái trong SQLite, và phục vụ giao diện Svelte ở `http://rolica.localhost:4747`. Mỗi agent là một tiến trình CLI thật. Lập trình chỉ là một loại việc; phần lõi không giả định gì về nội dung.

| Phần | Tệp | Việc |
|---|---|---|
| Danh sách hành động | `src/actions.rs` | Mọi thứ người dùng làm được. Giao diện và terminal cùng gọi vào đây |
| Lịch chạy | `src/engine.rs`, `src/integrate.rs` | Chọn việc, chọn CLI, chạy agent, gộp kết quả |
| Vòng đời nhiệm vụ | `src/mission.rs` | Dự án, kế hoạch, duyệt, kiểm tra cuối, nhận, hoàn tác |
| Cuộc trò chuyện | `src/chats.rs` | Tạo, đổi tên, ghim, cất, khôi phục, xoá, tách nhánh, tìm |
| Trưởng nhóm | `src/leader.rs`, `src/learn.rs` | Phiên trưởng nhóm, hộp tin, rút kinh nghiệm cho vai trò |
| Trao đổi giữa agent | `src/team.rs` | Nhắn, hỏi, xem ai đang làm gì |
| Công cụ cho agent | `src/mcp.rs` | MCP server của Rolica |
| Khởi động agent | `src/launch.rs` | Tham số, công cụ, biến môi trường, giới hạn của một lượt chạy |
| CLI | `src/harness/`, `src/clis.rs` | Claude (stream-json), Codex (app-server), còn lại qua ACP; hạn mức |
| Model | `src/models.rs`, `src/choose.rs` | Model, phiên bản, mức suy nghĩ mà CLI có; danh sách của người dùng; chọn cho từng việc |
| Cài đặt máy | `src/setup.rs`, `src/official.rs`, `src/fetch.rs` | Tải CLI từ nhà phát hành, đối chiếu chữ ký |
| Đổi phiên bản, gỡ | `src/update.rs`, `src/change.rs`, `src/remove.rs` | Tìm và tải bản mới; sao lưu, thay, quay lại; gỡ |
| Kho | `src/store.rs`, `src/gate.rs`, `src/oauth.rs` | Skill, MCP server, plugin; cổng tới MCP server |
| Cài và kiểm tra | `src/install.rs` | Thử sau khi cài, đọc hướng dẫn, sửa, ghi lại cách đã cài |
| Hook và quy tắc công cụ | `src/hooks.rs` | Một cách gọi tên công cụ cho mọi CLI |
| Giới hạn | `src/sandbox/`, `src/os/` | Một tệp cho mỗi hệ điều hành |
| Đăng nhập, khoá | `src/vault.rs`, `src/logins.rs` | Kho mã hoá; chỗ đăng nhập riêng của từng CLI |
| Ngôn ngữ | `src/lang.rs`, `src/translate.rs`, `lang/` | Chữ cho người dùng, tiếng Anh cho agent, nút dịch |
| Terminal của mọi hệ | `src/shells.rs`, `src/fonts.rs` | PATH và gợi ý lệnh cho từng shell; phông chữ của máy |
| Git | `src/git.rs` | Bản sao làm việc, gộp, lịch sử của thư mục thường |
| Vai trò, ngữ cảnh | `src/roles.rs`, `src/context.rs` | Thư viện vai trò, ghi chú dự án |
| HTTP, terminal | `src/api.rs`, `src/terminal.rs` | API, WebSocket, quyền; lệnh sinh ra từ danh sách hành động |

## Một danh sách hành động

Thêm một khả năng nghĩa là thêm một dòng vào `ACTIONS` và một nhánh trong `run`. Lệnh terminal tự có (`mission.show` thành `rolica mission show`). Test `the_page_and_the_terminal_can_do_the_same` thất bại nếu một hành động không có chỗ trên giao diện.

## Nơi làm việc

- **Dự án Git:** mỗi việc có worktree và nhánh riêng, như trước.
- **Thư mục thường:** Rolica giữ lịch sử trong một kho Git riêng ở thư mục dữ liệu (`folders/`), không đặt gì vào thư mục của người dùng ngoài `.rolica/context`. Tệp quá lớn và kho lồng bên trong được để ngoài bản sao, và agent được báo điều đó. Thư mục nằm trong một kho Git khác vẫn là dự án riêng nếu nó được tạo mới không chọn Git, nếu kho đó bỏ qua nó, chưa có commit, hoặc rộng quá mức được phép (ví dụ cả thư mục cá nhân). Các trường hợp còn lại, dự án là cả kho.
- **Không dự án:** một thư mục thường ở `~/Rolica/Chung`, tạo khi cần.
- **Nhiều dự án:** một nhiệm vụ có một `Part` cho mỗi nơi. Mỗi phần có nhánh, lệnh kiểm tra và lần gộp riêng; người dùng nhận tất cả cùng lúc.
- **Ngoài bản sao (`reach`):** việc nói về chính những tệp trên máy, như dọn thư mục Tải về, thì làm trực tiếp ở đó. Kế hoạch nêu rõ từng thư mục và người dùng phải đồng ý.

`Mission.grants` ghi những gì người dùng đã đồng ý: dự án, thư mục trực tiếp, MCP server, plugin, và việc không cần người soát. Việc thêm sau vượt ra ngoài đó thì bị từ chối.

## Dự án và cuộc trò chuyện

Dự án là nơi làm việc. Cuộc trò chuyện (`Chat`) là đơn vị công việc: có trưởng nhóm, phiên CLI, hộp tin và nhiệm vụ riêng. Một dự án có nhiều cuộc, chạy song song. `Mission`, `Run`, `Message`, `Question`, `Inbox` và `Proposal` đều mang mã `chat`. Ghi nhớ, quy tắc và khoá Git vẫn thuộc về dự án.

Cách quản lý theo mục Code của Claude Desktop: thư mục chứa nhiều phiên độc lập, ghim, gom và sắp xếp, chưa đọc, đổi tên, tách nhánh, cất thay vì xoá, tự cất. Dấu **+** cạnh từng dự án theo Antigravity; tìm trong nội dung và ghim cả dự án theo Codex.

- Trưởng nhóm biết tên các cuộc khác trong dự án và đọc được chúng (`read_conversation`), nhưng chỉ điều khiển nhiệm vụ của mình.
- Phiên bên ngoài (`take_lead`) nhận một cuộc trò chuyện. Mỗi dự án có nhiều nhất một phiên như vậy.
- Cuộc trò chuyện sinh ra cùng tin nhắn đầu tiên, nên không có cuộc nào rỗng. Tên lấy từ tin đó, rồi từ nhiệm vụ đầu tiên, trừ khi người dùng đã tự đặt.
- Bản sao mang theo lời đã nói, không mang nhiệm vụ. Trưởng nhóm mới đọc lại lời ấy ở lượt đầu.
- Cất và xoá bị từ chối khi còn nhiệm vụ mở, trừ khi có `cancel`.
- Dữ liệu phiên bản 2 (mỗi dự án một cuộc) được chuyển trong một giao dịch: cuộc cũ mang mã của dự án, nên thư mục và phiên CLI của trưởng nhóm tiếp tục được.
- `/api/state` chỉ gửi phần mới nhất và các cuộc chưa cất. Mở một cuộc thì trang tải trọn nó bằng `chat.show`.

## Giao diện

Mọi cỡ tính theo `rem`; 100% là 14 điểm ảnh, `--tiny` không bao giờ dưới 12. Xám giữ trang; hổ phách (`--you`) chỉ dành cho thứ đang chờ người dùng, xanh (`--run`) cho việc đội đang làm. Nút chính màu mực, để hổ phách không bị loãng.

- `Grip.svelte` là mép kéo của một khung. Cỡ nằm trong `look.panes` (rem, nên lớn theo chữ) và `localStorage`. Mép cũng nhận phím mũi tên và Enter.
- `motion.js` giữ mọi chuyển động (`fold`, `pop`, `slip`, `move`). Ai tắt chuyển động trong hệ điều hành thì thời lượng là 0. Chỉ tin mới mới có hiệu ứng; mở một cuộc cũ thì mọi thứ có sẵn.
- `Stream.svelte` thả chữ ra đều tay, vì CLI gửi từng cục.
- `Palette.svelte` (Ctrl K) dùng lại `chatMenu` và `chat.search`, không có danh sách hành động riêng.
- `act()` bỏ qua lần bấm thứ hai khi lần đầu cùng nội dung còn đang chạy.

**Tệp gửi kèm** đi hai bước: trang gửi từng tệp tới `/api/attach` (ghi thẳng ra đĩa, vào `attached/new/`), rồi `chat.send` chuyển chúng vào `attached/<chat>/`. Từ terminal thì chép. Trưởng nhóm và người làm của cuộc đó chỉ đọc được thư mục này (`reveal`). Tệp chưa gửi được dọn sau hai ngày.

## Vòng đời

Nhiệm vụ: `awaiting_approval → running → wrapping_up → in_review → merging → merged`.
Có thể quay lại `running` từ `wrapping_up` và `in_review` khi có thêm việc. `rejected` và `cancelled` là kết thúc.

Việc: `pending → running → integrating → done`. Rẽ sang `blocked` khi agent không đi tiếp được, lúc đó trưởng nhóm quyết định.

- Mỗi việc có quyền sửa có worktree và nhánh riêng. Rolica gộp phần mới nhất của nhiệm vụ vào đó, chạy lệnh kiểm tra, rồi mới gộp lên nhánh nhiệm vụ.
- Hai việc khai báo cùng tệp thì không chạy cùng lúc.
- Việc có quyền sửa nào cũng phải có một bước kiểm tra phía sau, trừ khi người dùng nói không cần (`unchecked`, hiện rõ trong kế hoạch). Bước kiểm tra ưu tiên CLI khác với CLI của người viết.
- Kết luận chỉ có giá trị cho bản code đã được đọc. Tác giả sửa xong thì kết luận cũ bị bỏ và bước kiểm tra chạy lại.

## Quy tắc khi sửa code

1. **Quyết định trạng thái phải giữ khoá `decide`**, và đọc lại trạng thái bên trong `db.update`. Mọi `await` đều là lúc người dùng có thể huỷ hoặc trưởng nhóm có thể thêm việc.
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
| `User` | Giao diện, lệnh `rolica` | Mọi hành động, gồm duyệt, nhận kết quả, trả lời, cho thêm quyền |
| `Leader` | Trưởng nhóm có sẵn (một cuộc trò chuyện) hoặc phiên bên ngoài | Lập kế hoạch, thêm việc, gửi review |
| `Worker` | Một lượt chạy | Nộp báo cáo, trao đổi với đội, gọi MCP server được giao |

Giao diện đăng nhập bằng liên kết dùng một lần, sau đó dùng cookie `HttpOnly; SameSite=Strict`. Máy chủ chỉ nghe trên máy này và kiểm tra `Host` cùng `Origin`. Trang có tên máy riêng, `rolica.localhost`, để cookie không tới các máy chủ khác trên cùng máy. Chrome và Firefox tự hiểu tên này, còn Safari hỏi hệ điều hành; hệ nào không trả lời thì trang nằm ở `http://[::1]:4747`, cũng là một tên riêng.

## Giới hạn

Agent, MCP server chạy trên máy, lệnh kiểm tra và lệnh chuẩn bị đều chạy qua `rolica __sandbox`.

- **Ghi:** bản sao của việc (nếu vai trò có quyền), thư mục tạm, cache gói, thư mục trạng thái của CLI đang dùng, và các thư mục trực tiếp đã được đồng ý.
- **Ẩn:** các đường dẫn trong `hidden_paths`, dữ liệu và cấu hình của Rolica, đăng nhập đã mã hoá, dự án gốc của người dùng, thư mục của các CLI khác.
- **Không chặn:** mạng TCP.

| Hệ | Cơ chế | Khác biệt |
|---|---|---|
| Linux 6.12 trở lên | Landlock và seccomp (`linux.rs`) | Chặn cả Unix socket, để agent không tới được D-Bus, kho mật khẩu và systemd. Kernel chưa có Landlock ABI 9 thì cấm hẳn socket `AF_UNIX` và io_uring |
| Linux cũ hơn | Cách nhìn đĩa riêng bằng namespace (`view.rs`) và seccomp | Landlock ở đó chưa có, hoặc chưa ngăn được việc gửi tín hiệu tới tiến trình khác. Mọi thứ thành chỉ đọc, thư mục ẩn bị một thư mục rỗng che, và agent chỉ thấy tiến trình của chính nó. Hệ cấm namespace (Ubuntu 24.04 mặc định) thì dùng Landlock ở mức kernel có |
| macOS | `sandbox-exec` (`macos.rs`) | Chặn thêm Apple Events, `launchctl`, `open`, `osascript` |
| Windows | Token ở mức toàn vẹn thấp hơn bình thường và không có quyền quản trị, job object (`windows.rs`) | Ghi: chỉ nơi mang nhãn mức thấp. Đọc: thư mục ẩn của người dùng mang nhãn không cho mức thấp hơn đọc; thư mục của Rolica chỉ mở cho người dùng. Mỗi agent bỏ đi một tổ hợp nhóm khác nhau (`S-1-2-0`, `S-1-2-1`, …), và chỗ riêng của nó chỉ mở cho đúng tổ hợp đó |

Những điều cần nhớ khi sửa phần Windows. Mỗi điều đã được thử trên máy thật, và `tests/windows.mjs` giữ lại phép thử:

- Đừng thêm danh sách danh tính hạn chế (restricting SIDs) vào token. TLS của chính Windows từ chối token đó, và `curl`, PowerShell, .NET không mở được trang nào. Thêm `WRITE_RESTRICTED` thì Node.js không chạy được tiến trình con.
- Đừng bỏ quyền `SeChangeNotifyPrivilege`: Git và Node.js không tìm được chính thư mục đang đứng.
- Một thư mục chỉ giữ được một nhãn. Thư mục ẩn có chỗ mở ở bên trong (dự án gốc, có `.git`) mang nhãn chỉ dành cho những gì nó chứa. Vì vậy agent thấy tên các tệp nằm ngay trong đó, nhưng không đọc được nội dung.
- `data/places.json` ghi chỗ nào đang mở cho ai. Tổ hợp được dùng lại, nên trước khi giao nó cho agent mới, những gì agent cũ để lại được đóng.
- Thư mục của người dùng được cho mượn trực tiếp mang nhãn mức thấp cho tới khi việc xong. Trong lúc đó agent khác đang chạy cũng vào được, và chương trình nằm trong đó chạy với ít quyền hơn.
- Tệp được *đổi chỗ* giữ quyền của chỗ cũ, chỉ tệp được *chép* mới nhận quyền của chỗ mới. CLI được giải nén ở một nơi rồi đổi chỗ vào `data/tools`, nên agent thấy tên tệp mà không mở được. Bản thân CLI vẫn chạy vì Rolica mở nó, còn chương trình đi kèm thì không: Codex báo "Access is denied" với mọi model cần `codex-code-mode-host`. `welcome` sửa quyền mỗi khi có agent mới, nên bản cài từ trước cũng tự khỏi.
- Bash của Git dùng chung một vùng nhớ theo tên thư mục cài đặt. Agent không vào được vùng mà cửa sổ Git Bash của người dùng đã tạo, nên Rolica chép Git vào `data/unix` cho agent. Cache gói cũng có chỗ riêng, `data/cache`.

### Các cách đã cân nhắc và không chọn

| Cách | Vì sao không |
|---|---|
| Container, máy ảo | Bắt người dùng cài thêm và có quyền quản trị; đăng nhập, trình duyệt và tệp của người dùng nằm ngoài đó |
| bubblewrap, firejail | Phải cài riêng trên từng distro. `view.rs` gọi cùng những lời gọi hệ thống đó |
| Người dùng Windows riêng | Cần quyền quản trị khi cài, và CLI không thấy đăng nhập của người dùng |
| AppContainer | Không gọi được `127.0.0.1`, nơi cổng MCP của Rolica nằm |
| Microsoft MXC (`mxc-sdk`) | Chỉ có trên các bản Windows 11 mới, kéo theo TLS thứ hai, máy ảo WSL và phần gửi số liệu |
| Sandbox có sẵn của từng CLI | Mỗi CLI một kiểu, có CLI không có, và không bao được MCP server hay lệnh kiểm tra |

`sandbox::strength` thử thật để biết máy giới hạn được đến đâu. Không giới hạn được ghi thì đội không chạy, trừ khi người dùng bật `allow_unsandboxed`; `Policy.required` chặn thêm một lần ngay lúc khởi động tiến trình. Việc bình thường mà không làm được (chạy `cmd`, sửa tệp có sẵn, gọi `127.0.0.1`) cũng tính là không giới hạn được. `ROLICA_OTHER_WAY=1` ép dùng cách cho Linux cũ, để thử.

Agent nộp báo cáo rồi mà không dừng thì bị dừng sau 90 giây, để không tốn hạn mức của người dùng. Khi agent kết thúc, mọi tiến trình mang nhãn của lượt đó cũng bị dừng, kể cả tiến trình đã tách nhóm.

## Đăng nhập và khoá

`vault.rs` giữ mọi thứ bí mật trong `data/vault.json`: từng mục mã hoá bằng AES-256-GCM, tên mục là dữ liệu xác thực kèm theo. Khoá của kho nằm ở nơi tốt nhất máy có:

| Hệ | Nơi giữ khoá |
|---|---|
| macOS | Keychain |
| Windows | DPAPI, gắn với tài khoản Windows |
| Linux | Secret Service (GNOME Keyring, KWallet), không có thì `systemd-creds`, không có nữa thì tệp chỉ chủ máy đọc được |

`logins.rs` cho mỗi CLI một chỗ ngồi (`Seat`): thư mục đăng nhập riêng, chỉ cho CLI biết bằng cách mà chính CLI đó hỗ trợ (`CODEX_HOME`, `COPILOT_HOME`, `CLAUDE_SECURESTORAGE_CONFIG_DIR`, `XDG_DATA_HOME`, `--gemini-dir`). Trên Linux thư mục này nằm trong bộ nhớ. Trên hệ khác, tệp chỉ tồn tại khi CLI đang chạy. CLI tự làm mới đăng nhập ở đó và Rolica cất bản mới vào kho.

- Đăng nhập (`Engine::sign_in`) là lúc người dùng tự làm trong chương trình của hãng, không có agent nào, nên không bị giới hạn và mở được trình duyệt.
- Trên macOS, Claude Code dùng Keychain. Trong giới hạn nó đọc được mà không ghi được, nên đăng nhập làm mới sẽ mất. Vì vậy Rolica không cho nó gọi `/usr/bin/security`, và nó tự chuyển sang ghi tệp vào chỗ ngồi.
- Copilot trên macOS và Windows tự dùng kho của hệ, nên Rolica không giữ hộ.
- OpenCode để token của tài khoản Console trong `opencode.db`, chung với các cuộc trò chuyện. Rolica chép các bảng đó ra `rolica-console.json` để cất vào kho, xoá khỏi cơ sở dữ liệu (`secure_delete`, `VACUUM`) trước khi tệp về đĩa, và ghi lại khi có người dùng. Không làm vậy thì token nằm trên đĩa không mã hoá.
- `setup::ways` là các cách đăng nhập của từng CLI, đều bằng lệnh của hãng. Riêng `codex login --with-api-key` chỉ nhận khoá qua đường ống, nên Rolica hỏi khoá (không hiện chữ) rồi chuyển thẳng cho nó.
- CLI mà người dùng đã đăng nhập từ trước vẫn chạy bằng đăng nhập đó. Giao diện nói rõ khi nó nằm trong tệp không mã hoá, và mời đăng nhập lại một lần.

## Ngôn ngữ

Chữ trong mã là tiếng Anh và cũng là khoá tra. `tr!("text {0}", x)` gói câu lại; `lang::local()` mở ra bằng ngôn ngữ của người dùng, `lang::english()` mở ra cho agent và nhật ký. Trên giao diện là `` tr`Hello ${name}` ``. Mỗi ngôn ngữ một tệp trong `lang/`, và test `every_text_is_there_in_every_language` nói câu nào còn thiếu.

- Agent nói với nhau, viết báo cáo và ghi chú bằng tiếng Anh; `check_english` trả lại báo cáo viết bằng tiếng khác. Trưởng nhóm nói với người dùng bằng ngôn ngữ của giao diện.
- Chữ tiếng Anh do agent viết có nút dịch. `translate.rs` nhờ một CLI đã đăng nhập, dùng model rẻ nhất, và nhớ bản dịch.
- Thêm câu mới: sửa mã, thêm vào `lang/vi.json`, rồi `node tests/words.mjs` để Antigravity dịch (tốn hạn mức của tài khoản đang đăng nhập) phần còn thiếu của các ngôn ngữ khác.
- Cửa sổ dòng lệnh không vẽ được chữ thì `lang::for_console()` bỏ dấu tiếng Việt, hoặc chuyển sang tiếng Anh.

## CLI chính chủ

`official.rs` chỉ biết địa chỉ của nhà phát hành và luôn đối chiếu mã kiểm tra họ công bố. Trước khi dùng một CLI có sẵn trên máy, Rolica so tệp chạy với bản phát hành cùng số phiên bản. Bản bị sửa hoặc không rõ nguồn thì không được chạy, trừ khi người dùng tắt `official_only`.

`install_piece` hỏi phiên bản mới nhất trước, rồi hỏi chính chương trình đang có; bằng hoặc mới hơn thì dừng, không tải (`Progress.same`). Sau khi cài mà một bản khác cùng tên vẫn đứng trước trong PATH, `tools/<tên>/path` đưa bản mới lên đầu; nếu không, lần cập nhật nào cũng tải mà không có tác dụng. Git, Node.js và uv của hệ thống thì để hệ thống lo.

## Vai trò

Trưởng nhóm tạo và sửa vai trò bằng `create_role`. `Role::widens` so bản mới với bản cũ: thêm quyền, MCP server, plugin, công cụ, nơi được sửa, hoặc bớt lệnh cấm thì thành đề xuất chờ người dùng. Đề xuất mới cho cùng một thứ thay đề xuất cũ. Mọi bản cũ được giữ.

`paths` nhận tệp, thư mục hoặc mẫu (`**/*.md`). Thay đổi ngoài đó bị bỏ. Phần bị bỏ được ghi vào báo cáo cho người làm tiếp, và nếu không còn gì thì việc chuyển sang bị kẹt thay vì "xong".

## Kho và cổng MCP

Thêm một thứ vào kho có hai bước: `look` tải về chỗ chờ và nói bên trong có gì, sẽ chạy gì; `take` đưa vào kho. Không bước nào chạy thứ vừa tải.

Sau đó `install.rs` kiểm tra trong nền (`check_soon`, hai món một lúc): có đủ chương trình, tải thư viện, đủ khoá, rồi khởi động từng server trong sandbox, hỏi danh sách công cụ và gọi thử một công cụ mà server khai là chỉ đọc. Kết quả là một `Proof`: `works`, `key`, `login`, `fix` hoặc `failed`. Món `failed` hay `fix` không được trao thêm cho ai.

- **AI chỉ điền phiếu.** Mã gọi một mô hình nhỏ, không công cụ, với tài liệu của tác giả; khoá được che trước (`cover`). `understood` chỉ giữ tên khoá, liên kết và chương trình có thật trong tài liệu. `allowed` chỉ cho đổi tham số, phiên bản và biến môi trường; chương trình, gói và máy chủ phải giữ nguyên. Người dùng xem lệnh đầy đủ và đồng ý thì mới áp dụng. Lý do: tài liệu của người lạ có thể chứa lệnh nhằm điều khiển AI.
- **Thư viện của plugin** theo quy tắc của Claude Code: có tệp khoá phiên bản, chỉ từ kho npm chính thức, có mã băm, chạy với `--ignore-scripts` trong sandbox.
- **Chỗ đã sửa** nằm ở `config/fixes.toml`, tách khỏi thứ tải về. Bản mới có cùng định nghĩa thì được sửa như cũ; định nghĩa đã đổi thì cách sửa không áp dụng nữa.
- **Cách đã cài** nằm ở `config/recipes/`, theo loại, tên và nguồn. Nó giữ định nghĩa đã chạy được, nên khi bản mới không khởi động thì Rolica đề nghị quay về bản đó trước khi hỏi AI.
- Mọi chỗ đọc rồi ghi lại tệp của kho giữ khoá `one_at_a_time`.

`update` gom các món theo nguồn. Kho Git được hỏi bằng `ls-remote` trước khi tải; thư mục và tệp không có phiên bản thì so bằng mã băm của nội dung (`mark`).

Agent không tự khởi động MCP server. Chúng gọi `/gate/TÊN` trên máy; Rolica khởi động server trong giới hạn của lượt chạy đó hoặc gọi server trên web. Nhờ vậy mọi CLI dùng được mọi server, khoá không lọt vào agent, và quy tắc công cụ cùng hook áp dụng như nhau.

## Hook

`hooks.rs` mô tả mỗi lần dùng công cụ theo một cách chung (`shell`, `edit`, `read`, `web`, `skill`, `mcp:SERVER/TOOL`). Mỗi CLI nối vào đó bằng cơ chế riêng của nó. Mã thoát 2 là từ chối, kèm lý do ở stderr.

| CLI | Hỏi trước và báo sau mỗi công cụ bằng |
|---|---|
| Claude Code | hook HTTP trong `settings.json` của lượt chạy |
| Codex | hook lệnh `rolica __hook`, truyền riêng cho phiên. Codex chỉ chạy hook mà nó được báo mã băm, nên Rolica xin danh sách rồi chỉ tin đúng hook của mình; hook lạ trong dự án vẫn không chạy |
| GitHub Copilot | plugin của lượt chạy (`--plugin-dir`) với cùng lệnh `rolica __hook` |
| OpenCode | plugin nhỏ `assets/opencode.js` |
| CLI khác qua ACP | câu hỏi xin phép của ACP; chỉ có phần hỏi trước |

Tất cả đi về `/hook/claude/…`. Bị từ chối theo cách này thì agent nghe lý do ngay và làm tiếp trong cùng một lượt. Nếu từ chối qua câu hỏi xin phép, nhiều CLI kết thúc lượt, và lượt sau tốn thêm hạn mức của người dùng. Tin của đồng đội cũng vào bằng đường này, giữa lúc đang làm. Với Codex, Copilot và OpenCode, hook bị lỗi thì công cụ cũng bị từ chối.

Quy tắc về lệnh nhìn xuyên qua `bash -c`, `sudo`, `env`, `xargs`, `find -exec` và đường dẫn đầy đủ. Quy tắc cho phép thì chặt hơn: từng lệnh phải được viết đúng như quy tắc. Đây là quy ước làm việc, còn hàng rào thật là giới hạn của hệ điều hành.

OpenCode tải một thư viện 180 MB cho việc viết plugin ở lần chạy đầu và chờ nó khi có plugin. Plugin của Rolica không cần, nên Rolica bảo npm bên trong OpenCode đừng tải (`npm_config_offline`), và trả lại bình thường cho lệnh của agent. Các lệnh hỏi nhanh như `opencode models` bỏ lại ổ khoá, nên chúng có thư mục trạng thái riêng.

## Agent nói chuyện với nhau

`tell_team` để lại lời nhắn, `ask_teammate` hỏi và chờ tối đa ba phút, `team_status` cho biết ai làm gì. Lời nhắn tới nơi cùng kết quả của lần dùng công cụ kế tiếp nếu CLI cho phép, hoặc khi lượt nói kết thúc. Thư mục `shared/` của nhiệm vụ dành cho tệp tạm dùng chung.

## Hết hạn mức

Hạn mức được hỏi mà không gọi model: Codex qua `account/rateLimits/read`, Copilot qua `account.getQuota` (`--headless --stdio`), agy qua `usage`; Claude báo trong lúc chạy. OpenCode Go qua `https://opencode.ai/inference/go/v1/usage` với khoá của chính gói đó (đổi địa chỉ bằng `OPENCODE_GO_USAGE_URL` trong `env` của CLI, dùng cho kiểm thử). `account` và `per_use` cho biết loại tài khoản, đọc từ `claude auth status --json`, `account/read` của Codex, quota của Copilot, và `auth.json` cùng `opencode.db` của OpenCode; agy không cho biết. Tài khoản có `on_request` ("Để dành") chỉ nhận việc ghi đích danh nó, hoặc làm trưởng nhóm khi đứng đầu `leader_harnesses`. Lượt chạy ghi lại model thật sự đã dùng (`used_model`), vì hãng có thể đổi model.

Mỗi adapter phân loại lỗi thành `Limited`, `Login` hoặc `Failed`. Với hai loại đầu, Rolica cho CLI đó nghỉ đến giờ mở lại, viết ghi chú bàn giao từ nhật ký (agent đã dừng không cần làm gì), rồi chạy tiếp trong cùng worktree bằng CLI khác. Lần chuyển này không tính là một lần thử hỏng. Danh sách `harnesses` của vai trò là thứ tự ưu tiên, không phải giới hạn.

**OpenCode có nhiều túi tiền cùng lúc** (`HarnessState::purse`): `free`, `opencode-go/`, `opencode/` và từng nhà cung cấp khác. `Engine::no_turns_left` chỉ cho túi của model vừa hỏng nghỉ (`empty`), không cho cả CLI nghỉ; `spent` xem túi này khi chọn model. Lỗi về tiền ("insufficient balance", "credit balance is too low"…) nghỉ 12 giờ thay vì 30 phút, vì chờ không làm có thêm tiền. `Offer::pays` nói model miễn phí, trong gói hay trả theo lượng dùng; bản thay thế và model dịch chữ không bao giờ tự chuyển sang loại tốn tiền. Rolica tắt agent đặt tiêu đề của OpenCode, vì nó tự gọi thêm một model nhỏ có tính tiền mà không ai chọn.

## Model, phiên bản và mức suy nghĩ

**Mỗi CLI tự nói nó có gì**, không tốn hạn mức. Không có danh sách nào ghi cứng trong mã; `models` trong cấu hình chỉ giúp CLI không trả lời.

| CLI | Hỏi ở đâu | Đặt bằng |
|---|---|---|
| Claude Code | `control_request` `initialize` qua stream-json; mức mặc định đọc từ `get_settings` sau khi chọn model | `--model`, `--effort` |
| Codex | `model/list` của `app-server` | `model` và mức trong lượt nói |
| OpenCode | `opencode models --verbose --refresh` (`variants` là các mức) | `session/set_config_option` |
| Antigravity | `agy models`, ghép mức vào tên (`gemini-helium-high`); `of_agy` gộp lại thành model và mức | như trên |
| Copilot | `models.list`; mức có khi chỉ hiện trong phiên | như trên |

**Danh sách phải luôn mới.** `probe` hỏi lại mỗi 3 phút khi có người xem, 10 phút khi không, thêm mỗi khi có người mở phần chọn model (`look_again`, nhiều nhất một lần mỗi phút) và ngay khi một model bị từ chối. `listed_at` là lần hỏi được gần nhất.

- OpenCode mới cài dùng danh sách đóng gói sẵn, có cả model đã bị bỏ, và `--refresh` báo thành công cả khi không ghi được kho đệm. Vì vậy lệnh hỏi có kho đệm riêng ghi được, và lượt chạy đọc đúng tệp đó qua `OPENCODE_MODELS_PATH`; nếu không, phiên bắt đầu bằng danh sách cũ và không biết model mới.
- OpenCode thoát mà không chờ đường ống nhận hết. Khi máy bận, Rolica từng chỉ nhận 39 trong 130 model, và những model còn lại trông như đã bị bỏ. Vì vậy câu trả lời dài của nó được ghi ra tệp (`whole_answer`), cả danh sách model lẫn `export`.
- Codex tự làm mới `models_cache.json` khi được hỏi. Copilot và agy trả lời từ máy chủ của hãng; chưa thấy chúng giữ kho đệm nào, nhưng cũng chưa thử được với một danh sách thay đổi. Danh sách của Claude Code đi theo chương trình, nên giao diện nhắc cập nhật khi có bản mới.
- Điều đã biết về model bị từ chối (`bad`) hết hiệu lực sau một ngày, và khi đổi bản CLI. `refused` được xoá khi đổi bản hoặc đổi tài khoản.

- `Offer` là một model gọi được. Tên ngắn của Claude (`opus`) luôn theo bản mới nhất, `latest` đánh dấu điều đó và `version` là bản hiện tại; tên đầy đủ thì cố định. Dòng model và phiên bản lấy từ trường CLI cho, không có thì đọc từ tên; không chắc thì để nguyên tên.
- Qua ACP phải đặt model trước, đọc lại `configOptions` từ câu trả lời, rồi mới đặt mức. OpenCode chỉ báo các mức sau khi đổi model; đọc ở `session/new` thì mức bị bỏ qua mà không ai biết. CLI giả trong `src/fake.rs` cũng làm như vậy để giữ lỗi này không quay lại.
- Claude và Codex khởi động được cả với tên không có thật, nên "khởi động được" không có nghĩa là có model. Tên gõ tay là chưa xác nhận cho đến khi một lượt chạy xong (`proven`). Ba CLI kia từ chối ngay.
- Mức mà model không có thì đổi sang mức gần nhất và ghi thông báo. `Run` giữ cả điều đã yêu cầu và điều CLI nói là đã dùng (`used_model`, `used_effort`).

**Chọn cho một việc** (`choose.rs`), theo thứ tự: người dùng chọn cho việc đó; trưởng nhóm chỉ đích danh, chỉ trong `picks`; model hoặc mức ghi riêng ở vai trò; độ khó qua `picks`. `picks` là các dòng `độ-khó model mức [ultracode]` của từng CLI. Độ khó không có dòng thì dùng dòng gần nhất, ngang nhau thì dòng mạnh hơn. Chuyển sang CLI khác thì giữ độ khó và bỏ tên model. Chưa đặt gì thì `suggest` tự lập danh sách và giữ `model` cũ cho việc vừa; nếu không có gì cho biết model nào mạnh hơn thì nó không đoán.

**Bản đã chọn không còn:** cài đặt không bị sửa. Bản mới nhất cùng dòng làm thay, không có thì dòng `picks` gần nhất, kèm thông báo. Không lấy được danh sách thì không coi là đã mất.

**Ultracode** cần đủ ba thứ: `Workflow` trong `--tools` và `--allowedTools`, `enableWorkflows` và `ultracode` trong settings của lượt chạy. Chỉ người dùng bật được. Agent con chạy trong cùng tiến trình CLI, nên cùng giới hạn và cùng hook; chúng không nộp được báo cáo thay agent chính. Lượt chạy chỉ kết thúc khi agent con đã xong, và lượt token được cộng từ `modelUsage` vì phần `usage` chỉ tính agent chính.

## Kiểm thử

`tests/everywhere.rs` (ba hệ điều hành) và `tests/e2e.rs` (thêm phần riêng của Linux) chạy binary thật, giới hạn thật và Git thật. Agent là `rolica __fake-agent`, một ACP agent làm theo kịch bản JSON (`src/fake.rs`). Lỗi nào từng gặp ở lịch chạy hay sandbox thì có một kịch bản ở đó.

`tests/twice.rs` làm mỗi hành động hai lần liền: lần hai phải cho kết quả y như cũ hoặc nói rõ vì sao không còn gì để làm. Hành động mới mà không có mặt ở đó thì bài kiểm thử hỏng.

`tests/upgrade.sh` chạy trọn việc nâng cấp, quay lại, cài lại và gỡ bằng chương trình thật, mỗi cảnh một HOME riêng và chạy cùng lúc: `tests/upgrade.sh target/debug/rolica [rolica-1.0.1] [cảnh…]`. "Bản mới hơn" là chính bản này với số khác. Cần Linux. `tests/install.sh` thử tập lệnh cài trên cả ba hệ: cài, chạy lại, gỡ giữ dữ liệu, cài lại, xoá hết.

`tests/real.rs` còn thử OpenCode chính hãng với từng túi đã cạn (miễn phí, Go, Zen) và một danh sách model cũ để lại trong máy. `tests/real.rs` cài năm CLI bản mới nhất từ hãng rồi cho Claude Code, Codex, OpenCode và Copilot làm một nhiệm vụ với model giả lập (`tests/mock_model.py`), nên không cần tài khoản. Bài này cũng xem yêu cầu gửi đi có đúng model, phiên bản và mức không, và agent con của Claude Code có ở trong giới hạn không. Antigravity không cho đổi địa chỉ model, nên chỉ đọc lại được trạng thái phiên. Nó tải vài trăm MB, vì vậy chỉ chạy khi được gọi: `cargo test --test real -- --ignored --nocapture`. `ROLICA_TEST_HERE="claude codex"` dùng CLI có sẵn trên máy.

`tests/distros.sh` chạy `everywhere` trong container của nhiều distro Linux. `ROLICA_OTHER_WAY=1` chạy cùng bộ kiểm thử với cách giới hạn dự phòng.

`tests/newcomer.mjs` là một người chưa từng dùng máy tính: mở lần đầu trên máy không có mạng, rồi giao việc, trả lời, duyệt, xem, nhận, hoàn tác một lá thư, tạo dự án, và giao việc chỉ bằng bàn phím. Nó bấm vào chữ nhìn thấy được, như người thật. Mỗi màn hình được đo ở nền sáng, nền tối và cửa sổ hẹp:

- nút và ô nhập nào cũng có tên; chỗ bấm rộng ít nhất 24 điểm ảnh; không phải cuộn ngang
- chữ tương phản ít nhất 4,5 (chữ lớn: 3) và không nhỏ hơn 12 điểm ảnh
- không có từ chỉ người lập trình mới hiểu, trừ vài trang được ghi rõ trong tệp
- từ lúc muốn tới lúc nhận thư không quá 6 lần bấm

Nửa sau của bài (`newer`) là lúc có bản mới: bấm cập nhật, cửa sổ tự trở lại với chữ đang viết, rồi gỡ Rolica.

Cuối nửa đầu có phần dùng tay với chuyển động bật: kéo mép các khung, mở lại xem cỡ có được nhớ, phím tắt, bảng lệnh, thả tệp, chuột phải, thanh bên trong cửa sổ hẹp.

## Lời nói với người dùng

Lỗi kỹ thuật có hai nơi đến. `src/plain.rs` nói lại bằng lời thường cho người dùng (mất mạng, đĩa đầy, trang bận, trợ lý AI dừng giữa chừng). Nguyên văn nằm trong nhật ký, trong lượt chạy, và ở `Task.reason` cho trưởng nhóm; `Task.waiting` là câu người dùng đọc. Khi thêm một lý do mới cho `block`, hãy viết cả hai.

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

Bản sao lưu trước khi đổi phiên bản là chuyện khác; xem mục dưới.

## Đổi phiên bản

Nút trên trang, `rolica update` và `install.sh`/`install.ps1` chỉ khác nhau ở chỗ tải về. Cả ba kết thúc bằng `rolica install` của chương trình **mới** (`change::install`), nên bản 1.0.1 không biết gì về việc này vẫn được bảo vệ.

1. `update.rs` đọc tệp `VERSION` của trang phát hành. Không có tệp đó (các bản đầu) thì hỏi API của GitHub, rồi tới `gh`. Không hỏi được là lỗi, không bao giờ là "đã mới nhất". Sau đó: xem chỗ trống, tải vào `data/new`, đối chiếu SHA256, chạy thử `--version`.
2. `change::install` giữ `data/change.lock` (`Turn`: mỗi lúc một người) và ghi từng bước vào `data/change.json` (`Journal`): `Stop` → `Backup` → `Swap` → `Start`. Hỏng hoặc bị ngắt từ `Swap` trở đi thì đi `Back` → `Program`.
3. Trước khi sao lưu phải lấy được `data/lock`, tức máy chủ cũ đã dừng hẳn. Khoá được giữ tới lúc khởi động bản mới, nên cầu `rolica mcp` không chen vào được.
4. Bản mới đạt khi `/api/health` hai lần báo đúng phiên bản. Máy chủ chạy ổn cũng tự đóng nhật ký (`proven`).

`Client::ensure` gọi `settle` khi thấy còn nhật ký, nên lần mở sau làm nốt việc dở. Bản sao lưu nằm ở `data/backups/<giây>-<phiên bản>/`, giữ hai bản, không có `vault.*` và `tools/` (trên macOS cài đặt và dữ liệu chung một thư mục, nên chỉ những tên trong `remove::SETTINGS` được chép); vì vậy quay lại không đè đăng nhập mới bằng token cũ. Khi ổ đĩa hết chỗ giữa chừng, việc quay lại đổi tên tệp thay vì chép.

Khi viết phần này, đừng quên: việc trong `change.rs` phải làm lại được từ đầu ở mọi bước, vì có thể mất điện ở bất kỳ dòng nào. `ROLICA_DIE_AT=<bước>` làm chương trình tự chết ở bước đó để thử.

## Gỡ

`remove.rs` dùng chung khoá và nhật ký với phần trên. `look` chỉ đọc; `steps` làm và gom những gì chưa dọn được thay vì dừng lại. Xoá thư mục không bao giờ đi theo symlink (`os::wipe`), và `apart` từ chối nếu có dự án nằm trong thư mục của Rolica. Nhánh chưa gộp thì để lại.

Dòng Rolica thêm vào tệp shell có dấu `# added by Rolica`. Tệp vốn trống hoặc không có dấu xuống dòng ở cuối được đánh dấu thêm, để gỡ xong tệp giống hệt lúc đầu.

Máy chủ có thể được gọi dậy ngay trước khi chương trình biến mất. `Paths::resolve` và `may_serve` vì thế xem chương trình của mình còn đó không.

Agent không gọi được hai hành động này: `not_for_agents` chặn ở terminal, và token của agent không vào được API của người dùng.

## Trưởng nhóm quên việc

Có lúc chỉ trưởng nhóm mới gỡ được: mọi việc còn lại đều bị vướng, hoặc lần kiểm tra cuối thất bại. Nếu khi đó không ai đang làm, không có tin chờ và không có câu hỏi cho người dùng, Rolica nhắc trưởng nhóm sau 10 giây, tối đa hai lần. Sau đó người dùng được báo một lần.

## Commit mới của nhánh chính

Nhiệm vụ tách nhánh lúc được duyệt. Khi trưởng nhóm cho chạy lại hoặc thêm việc, Rolica gộp các commit mới của nhánh chính vào trước, vì đó thường là thứ việc ấy đang chờ. Nếu xung đột thì bỏ qua, bước gộp cuối nhiệm vụ sẽ xử lý.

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
