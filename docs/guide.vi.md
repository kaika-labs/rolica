# Hướng dẫn dùng Rolica

[English](guide.md) · **Tiếng Việt**

Mọi thứ Rolica làm được, trên giao diện và trong terminal. Bạn mới dùng thì đọc [Mở lần đầu](#mở-lần-đầu) và [Nhiệm vụ đầu tiên](#nhiệm-vụ-đầu-tiên); phần còn lại tra khi cần.

1. [Mở lần đầu](#mở-lần-đầu)
2. [Nhiệm vụ đầu tiên](#nhiệm-vụ-đầu-tiên)
3. [Trong lúc đội làm](#trong-lúc-đội-làm)
4. [Kết quả](#kết-quả)
5. [Dự án và cuộc trò chuyện](#dự-án-và-cuộc-trò-chuyện)
6. [Tài khoản AI và hạn mức](#tài-khoản-ai-và-hạn-mức)
7. [Vai trò](#vai-trò)
8. [Kho công cụ: skill, MCP server, plugin](#kho-công-cụ-skill-mcp-server-plugin)
9. [Hook: việc tự động](#hook-việc-tự-động)
10. [Đề xuất và quy tắc chung](#đề-xuất-và-quy-tắc-chung)
11. [Ngôn ngữ, cỡ chữ, phông chữ](#ngôn-ngữ-cỡ-chữ-phông-chữ), [khung bên và phím tắt](#khung-bên-và-phím-tắt)
12. [Terminal](#terminal)
13. [Dùng Claude Code làm trưởng nhóm](#dùng-claude-code-làm-trưởng-nhóm)
14. [Mọi cài đặt](#mọi-cài-đặt)
15. [An toàn](#an-toàn)
16. [Tệp, sao lưu, cập nhật, gỡ bỏ](#tệp-sao-lưu-cập-nhật-gỡ-bỏ)
17. [Khi có trục trặc](#khi-có-trục-trặc)

## Các từ dùng ở đây

| Từ | Nghĩa |
|---|---|
| **CLI** | Chương trình chính chủ của hãng AI: Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity |
| **Agent** | Một CLI đang làm một việc |
| **Vai trò** | Agent giỏi gì, làm theo cách nào, được phép làm gì |
| **Trưởng nhóm** | Agent trò chuyện với bạn, lập kế hoạch và giao việc |
| **Cuộc trò chuyện** | Nơi bạn nhờ một việc và bàn về nó. Mỗi cuộc có trưởng nhóm riêng, và nhiều cuộc chạy cùng lúc trong một dự án |
| **Nhiệm vụ** | Một điều bạn giao cho đội, từ kế hoạch tới kết quả |
| **Việc** | Một bước của nhiệm vụ, do một agent làm |

## Mở lần đầu

Mở **Rolica** từ danh sách ứng dụng, hoặc gõ `rolica`. Rolica chạy ngầm và mở một trang trong trình duyệt. Đóng trang thì đội vẫn làm tiếp.

Trang dẫn bạn qua ba bước:

1. **Chọn trợ lý.** Đánh dấu những tài khoản AI bạn có. Rolica tải từng CLI từ chính hãng và kiểm tra trước khi dùng.
2. **Đăng nhập.** Bấm *Đăng nhập*. Một cửa sổ mở ra với chương trình của hãng, bạn đăng nhập ở đó. Rolica không bao giờ thấy mật khẩu của bạn.
3. **Bắt đầu dùng Rolica.**

Chưa có tài khoản nào? OpenCode dùng thử được mà không cần tài khoản, bằng các model miễn phí với hạn mức nhỏ.

Trong terminal:

```bash
rolica setup              # hỏi từng bước
rolica setup --yes        # cài tất cả, không hỏi
rolica setup status       # đã có gì, còn thiếu gì
rolica setup install claude node
rolica login claude       # claude, codex, agy, copilot hoặc opencode
```

`setup install` cài được: `git`, `claude`, `codex`, `agy` (Antigravity), `copilot`, `opencode`, `node` và `uv` (nhiều MCP server cần), `app` (biểu tượng trong danh sách ứng dụng).

## Nhiệm vụ đầu tiên

Ở **Trang chủ**, viết điều bạn cần như nhắn cho một người giúp việc, chọn nơi làm ở ô *Làm ở*, rồi bấm **Giao việc**. Việc hằng ngày thì cứ để không chọn dự án. Trưởng nhóm càng biết rõ mục đích, người đọc và định dạng thì kế hoạch càng tốt.

Nếu có điều chưa rõ, trưởng nhóm sẽ hỏi. Bạn chọn một câu trả lời hoặc tự viết.

Sau đó bạn nhận được **kế hoạch**: gồm những việc gì, ai làm, theo thứ tự nào. Mục *Khi bạn đồng ý, đội được phép* nêu những điều khác thường:

- làm cả trong dự án khác
- thay đổi trực tiếp trong một thư mục trên máy
- dùng một số kết nối hoặc plugin
- giao kết quả mà không có người soát lại

Bạn có ba lựa chọn: **Đồng ý, bắt đầu**, **Muốn đổi** (nói điều cần đổi để trưởng nhóm sửa kế hoạch), hoặc **Bỏ**. Đội chỉ làm trong phạm vi bạn đã đồng ý. Trưởng nhóm có thể thêm vài việc về sau, nhưng không thêm được quyền.

Trước khi đồng ý, bạn có thể bấm vào một việc để chọn *Người làm*: vai trò, độ khó, CLI, mô hình cùng phiên bản, và mức suy nghĩ. Thẻ kế hoạch hiện những điều này ở từng việc.

Trong terminal:

```bash
rolica chat send "Viết thư mời họp phụ huynh, dài một trang"
rolica question list
rolica question answer MÃ_CÂU_HỎI "17 giờ thứ Sáu"
rolica mission show last
rolica mission approve last
rolica mission reject last "Ngắn hơn, bỏ người soát thứ hai"
rolica mission assign last MÃ_VIỆC --cli codex --role writer
rolica mission assign last MÃ_VIỆC --difficulty hard
rolica mission assign last MÃ_VIỆC --cli claude --model claude-opus-5-5 --effort xhigh
```

`last` là nhiệm vụ mới nhất. `rolica mission show` in ra các mã mà những lệnh khác cần.

## Trong lúc đội làm

Bạn xem nhiệm vụ theo **Sơ đồ**, **Danh sách**, **Thời gian** hoặc **Trao đổi trong đội**. Bấm vào một việc để xem:

- agent đang làm gì, từng bước một
- báo cáo: đã làm gì, có bằng chứng gì
- những thay đổi
- yêu cầu đã giao

Lúc nào bạn cũng can thiệp được:

| Bạn muốn | Trên giao diện | Trong terminal |
|---|---|---|
| Dừng tất cả một lúc rồi chạy tiếp | *Tạm dừng*, *Chạy tiếp* | `rolica mission pause last`, `resume` |
| Bỏ nhiệm vụ | *Huỷ* | `rolica mission cancel last` |
| Dừng một agent, việc được giao lại | *Dừng* trong việc đó | `rolica run stop MÃ_LƯỢT` |
| Làm lại một việc bị kẹt | *Làm lại*, kèm chỉ dẫn | `rolica task retry MÃ_VIỆC "Dùng tệp thứ hai"` |
| Xem agent đã làm gì | bấm vào việc | `rolica run log MÃ_LƯỢT`, `rolica task diff MÃ_VIỆC` |
| Nhắn trưởng nhóm | cuộc trò chuyện | `rolica chat send --chat last "…"` |

Đội phối hợp như sau:

- Những việc không phụ thuộc nhau chạy cùng lúc. Những việc đụng cùng tệp thì chờ nhau.
- Các agent nhắn và hỏi lẫn nhau.
- Việc có thay đổi thì được người khác soát, nếu được thì bằng CLI khác. Chưa đạt thì trả lại, tối đa ba vòng, sau đó trưởng nhóm quyết định.
- Khi cần bạn quyết định, máy hiện thông báo.

## Kết quả

Khi đội làm xong, mở **Xem kết quả**. Ở đó có cách xem thử, từng tệp với nút *Xem*, thay đổi theo từng dòng, các kiểm tra tự động và phần việc của mỗi người.

- **Nhận kết quả** đưa kết quả vào dự án.
- **Nhờ sửa lại**: viết bằng lời của bạn, hoặc góp ý vào từng dòng ở mục *Thay đổi*.
- **Hoàn tác** đưa mọi thứ về như cũ, kể cả sau khi đã nhận.
- *Lưu một bản về máy* lưu riêng một tệp ra chỗ khác.

Kiểm tra ghi *hỏng từ trước* nghĩa là đã hỏng trước nhiệm vụ này. *có lỗi mới* nghĩa là xuất hiện lỗi chưa từng có.

```bash
rolica mission diff last
rolica mission preview last bao-cao.html
rolica mission changes last "Rút ngắn phần mở đầu"
rolica mission accept last
rolica mission undo last
```

Nếu dự án vừa thay đổi trong lúc đó, đội gộp và kiểm tra lại, rồi hỏi bạn một lần nữa.

## Dự án và cuộc trò chuyện

Bạn không bắt buộc phải có dự án. Việc không thuộc dự án nằm ở **Việc chung**, trong thư mục `Rolica/Chung` thuộc thư mục cá nhân của bạn.

Dự án gom việc lại một chỗ, và đội nhớ những gì học được về nó. Bấm **Thêm dự án** rồi tạo mới hoặc chọn một thư mục có sẵn. Thư mục không cần dùng Git: Rolica giữ lịch sử ở nơi khác và chỉ đặt phần ghi nhớ của nó vào thư mục của bạn.

```bash
rolica project new "Chuyến đi gia đình"
rolica project new Shop --git
rolica project add ~/Documents/LuanVan
rolica project list
rolica project open "Chuyến đi gia đình"
rolica chat send --project "Chuyến đi gia đình" "Lên lịch ba ngày ở Đà Lạt"
```

Một nhiệm vụ có thể làm trong nhiều dự án, bạn chỉ cần nói với trưởng nhóm là những dự án nào. Nhiều dự án có thể chạy cùng lúc.

**Ghi nhớ.** Sau mỗi nhiệm vụ, điều đội học được sẽ được kiểm tra rồi ghi vào `.rolica/context/` trong dự án. Đọc ở mục *Ghi nhớ*, hoặc `rolica project notes --project Shop`.

**Với dự án lập trình**, trong *Cài đặt dự án*:

| Mục | Để làm gì |
|---|---|
| Lệnh kiểm tra | Phải đạt thì việc mới được gộp. Để trống thì trưởng nhóm tự tìm |
| Lệnh chuẩn bị | Chạy một lần trong mỗi bản sao mới, ví dụ `npm ci` |
| Thư mục dùng chung | Thư mục ngoài Git mà đội được đọc, ví dụ `node_modules` |

```bash
rolica project edit Shop --checks "npm test" "npm run lint"
rolica project edit Shop --setup "npm ci" --links node_modules
rolica project edit Shop --pinned       # giữ ở đầu danh sách
rolica project edit Shop --archived     # ẩn đi, tệp của bạn vẫn còn
```

### Cuộc trò chuyện

Mỗi việc nên có một cuộc trò chuyện riêng. Trưởng nhóm khi đó chỉ nhớ đúng việc ấy, nên trả lời sát hơn và tốn ít hạn mức hơn. Những gì đội học được về dự án thì mọi cuộc trò chuyện đều dùng chung.

**Mở cuộc mới:** bấm *Cuộc trò chuyện mới* (Ctrl Shift O), hoặc dấu **+** cạnh tên dự án. Rolica tự đặt tên theo việc bạn nhờ.

Thanh bên xếp các cuộc trò chuyện dưới dự án của chúng. Dấu tròn cho biết tình trạng:

| Dấu | Nghĩa |
|---|---|
| vàng | đang chờ bạn trả lời, duyệt hoặc xem kết quả |
| nhấp nháy | đội đang làm |
| đậm, màu khác | có tin mới bạn chưa đọc |
| vòng rỗng | yên lặng |

Nút sắp xếp cạnh chữ *Dự án* đổi cách gom (theo dự án, ngày, tình trạng, hoặc không gom) và thứ tự.

Nút **⋯** của mỗi cuộc trò chuyện:

| Muốn | Bấm | Terminal |
|---|---|---|
| Đổi tên | *Đổi tên*, hoặc bấm vào tên ở đầu trang. Để trống thì Rolica tự đặt | `rolica chat edit MÃ --title "Khách mời"` |
| Giữ ở đầu danh sách | *Ghim lên đầu* | `rolica chat edit MÃ --pinned` |
| Để dành đọc sau | *Đánh dấu chưa đọc* | `rolica chat edit MÃ --unread` |
| Thử hướng khác mà không đụng tới cuộc cũ | *Nói tiếp trong một bản sao* | `rolica chat fork MÃ` |
| Dọn khỏi danh sách | *Cất đi*. Nhắn vào đó thì nó trở lại | `rolica chat archive MÃ`, `rolica chat restore MÃ` |
| Xoá hẳn | *Xoá*. Kết quả đã nhận vẫn nằm trong dự án | `rolica chat delete MÃ` |

Còn việc chưa xong thì Rolica hỏi lại trước khi huỷ; trong terminal thêm `--cancel`.

**Gửi kèm tệp:** bấm biểu tượng kẹp giấy, kéo tệp thả vào cửa sổ, hoặc dán ảnh. Đội đọc một bản sao, nên tệp gốc của bạn không bị đụng tới; bản sao mất đi khi bạn xoá cuộc trò chuyện. Mỗi tệp nhiều nhất 500 MB. Tin viết dở vẫn còn đó khi bạn đóng cửa sổ rồi mở lại.

**Tìm lại:** nhấn Ctrl K rồi gõ vài chữ; ô này tìm cả tên lẫn nội dung đã nói, và chạy được mọi lệnh khác. Trang *Tất cả cuộc trò chuyện* có thêm những cuộc đã cất và dự án đang ẩn.

```bash
rolica chat list                  # thêm --archived để xem những cuộc đã cất
rolica chat search "phụ huynh"
rolica chat send "Xem giúp bảng này" --files bang-luong.xlsx
rolica chat --chat MÃ             # nói tiếp cuộc này
rolica chat --continue            # nói tiếp cuộc gần nhất
```

Rolica có thể tự cất: xem `archive_when_taken` và `archive_after_days` trong [cài đặt](#mọi-cài-đặt). Cuộc đã ghim hoặc còn việc thì không bị cất.

## Tài khoản AI và hạn mức

Trang **Tài khoản AI** cho biết từng CLI đã sẵn sàng chưa, còn bao nhiêu hạn mức, khi nào đầy lại, và đội đã dùng bao nhiêu. Có hãng không cho biết còn bao nhiêu; khi đó Rolica tự nhận ra lúc hết.

**Khi hết hạn mức**, việc dang dở được chuyển cho CLI khác, cùng vai trò, kèm ghi chú đã làm đến đâu. Nếu không còn CLI nào, việc chờ và tự chạy tiếp khi hạn mức mở lại.

**Có hay không có tài khoản, dùng gói hay trả theo lượng dùng.** Trang này ghi rõ mỗi CLI đang dùng loại tài khoản nào, nếu CLI có cho biết:

| CLI | Các cách dùng |
|---|---|
| OpenCode | Không cần tài khoản, bằng các mô hình miễn phí. OpenCode Go, gói theo tháng. OpenCode Zen, dùng bao nhiêu trả bấy nhiêu. Tài khoản OpenCode Console qua trình duyệt. Hoặc khoá hay đăng nhập của nhà cung cấp khác |
| Claude Code | Gói Claude, đăng nhập riêng của công ty (SSO), hoặc Anthropic Console, dùng bao nhiêu trả bấy nhiêu. Chưa đăng nhập thì không dùng được |
| Codex | Tài khoản ChatGPT, miễn phí hoặc có gói, hoặc khoá API của OpenAI, dùng bao nhiêu trả bấy nhiêu |
| GitHub Copilot | Tài khoản GitHub, với Copilot miễn phí hoặc trả phí |
| Antigravity | Tài khoản Google, miễn phí hoặc có gói |

Nút *Đăng nhập* và *Đổi tài khoản* cho bạn chọn khi có nhiều cách. Trong terminal, ghi cách đó sau tên: `rolica login opencode go`. Tài khoản trả theo lượng dùng thì không có số lượt nên không hiện số nào; khi hết tiền, việc chuyển sang CLI khác.

**OpenCode dùng được nhiều loại cùng lúc.** Mỗi mô hình ghi rõ là *miễn phí*, *có trong gói* hay *trả tiền theo lần dùng*. Khi phần miễn phí hoặc gói hết lượt thì chỉ phần đó nghỉ, phần khác vẫn làm việc. Rolica không bao giờ tự gợi ý mô hình tốn tiền theo lần dùng; nó chỉ được dùng khi bạn đưa vào danh sách hoặc chọn cho một việc.

Với mỗi tài khoản, bạn chọn được:

- *Để dành tài khoản này*: chỉ dùng cho việc ghi đích danh nó trong kế hoạch, không dùng để thay tài khoản khác. Hợp với tài khoản ít lượt.
- *Tạm không dùng*
- *Mô hình AI theo độ khó*: xem [bên dưới](#mô-hình-phiên-bản-và-mức-suy-nghĩ)
- *Số người cùng dùng một lúc*

```bash
rolica cli list
rolica cli check                                        # hỏi lại hãng ngay
rolica cli retry claude                                 # dùng lại CLI đang bị tạm nghỉ
rolica login claude console                             # đăng nhập cách khác: plan, sso, console
rolica login codex key                                  # plan, code, key
rolica login opencode go                                # go, zen, console, other
rolica cli forget codex                                 # Rolica không giữ đăng nhập của nó nữa
rolica settings set harness.codex.on_request true       # để dành
rolica settings set harness.copilot.enabled false
rolica settings set harness.claude.max_parallel 2
rolica settings set harness.agy.max_access read         # chỉ đọc và kiểm tra
```

### Mô hình, phiên bản và mức suy nghĩ

Trưởng nhóm chấm mỗi việc là *dễ*, *vừa*, *khó* hoặc *khó nhất*. Mỗi CLI có một danh sách cho biết mô hình nào làm việc ở độ khó đó và suy nghĩ kỹ đến đâu. Khi bạn chưa sửa dòng nào, Rolica gợi ý sẵn danh sách; mô hình mặc định bạn đặt trước đây vẫn được giữ cho việc vừa.

Mỗi dòng gồm mô hình, phiên bản và mức suy nghĩ. Rolica hỏi chính CLI xem có những gì, và chỉ hiện các mức mà phiên bản đó có.

**Danh sách luôn là bản mới nhất.** Các hãng thêm và bỏ mô hình liên tục. Rolica hỏi lại vài phút một lần, mỗi khi bạn mở phần chọn mô hình, và hỏi ngay khi một mô hình bị từ chối. Bên dưới danh sách có ghi lần hỏi gần nhất. Riêng Claude Code mang danh sách theo chương trình, nên mô hình mới có thể cần bản Claude Code mới; Rolica báo khi có bản mới.

- **Phiên bản.** Với Claude, bạn chọn được *Luôn mới nhất* (có ghi đang là bản nào) hoặc một bản cố định. Các CLI khác chỉ có bản cố định.
- **Bản không có trong danh sách.** Với Claude và Codex, chọn *Bản khác, tự gõ tên…* rồi gõ tên. Bản đó mang chữ *chưa xác nhận* cho đến khi có người trong đội chạy được bằng nó.
- **Hai dòng cùng độ khó.** Dòng sau làm thay khi dòng trước hết lượt.
- **Bản bạn chọn không còn nữa.** Bạn được báo, một bản cùng dòng làm thay, và lựa chọn của bạn giữ nguyên.
- **Mức mà mô hình không có.** Rolica dùng mức gần nhất và báo cho bạn.

Trưởng nhóm chỉ dùng được những gì có trong danh sách của bạn. Riêng bạn chọn được bất kỳ mô hình nào cho một việc trước khi đồng ý kế hoạch, và đặt được mô hình hoặc mức riêng cho một vai trò ở trang *Đội ngũ*.

**Ultracode** là một nút bật cho các mô hình Claude mới. Khi bật, Claude Code tự lên kế hoạch rồi cho nhiều trợ lý con làm cùng lúc. Kết quả rất kỹ nhưng hết lượt nhanh hơn nhiều lần, nên nó tắt sẵn cho đến khi bạn bật ở một dòng hoặc cho một việc. Các trợ lý con vẫn ở trong giới hạn của việc đó, và khi bạn dừng việc thì chúng cũng dừng.

```bash
rolica cli models claude                                # có những gì, và ai làm việc nào
rolica cli models claude --picks "easy haiku low" --picks "normal opus" --picks "hard claude-opus-5-5 high" --picks "hardest opus max"
rolica cli models claude --picks "hard opus high ultracode"   # một dòng này làm mọi việc
rolica cli models claude --picks ""                     # trở lại gợi ý
```

**Bản mới.** Rolica hỏi hãng vài giờ một lần. Có bản mới thì hiện nút *Cập nhật lên …*; đang là bản mới nhất thì không tải lại gì. `rolica setup install claude` làm việc đó trong terminal, và `rolica cli check` hỏi ngay.

**Chỉ dùng chương trình chính chủ.** Rolica so từng CLI với bản hãng phát hành, và không chạy bản bị sửa hay không rõ nguồn. Nút *Cài bản chính chủ* sẽ khắc phục.

**Đăng nhập** làm qua Rolica được giữ ở dạng mã hoá. Khoá mở nằm trong Keychain trên macOS, gắn với tài khoản Windows trên Windows, và trong kho mật khẩu trên Linux. Nếu bạn đã đăng nhập một CLI từ trước thì vẫn dùng được; hãy đăng nhập lại một lần qua Rolica để nó cũng được mã hoá. Trên macOS và Windows, Copilot tự giữ đăng nhập trong kho của hệ điều hành.

## Vai trò

Trang **Đội ngũ** cho thấy từng người và kết quả làm việc của họ. Có sẵn:

| Dành cho | Vai trò (tên dùng trong lệnh) |
|---|---|
| Mọi loại việc | Trợ lý (`assistant`), người viết (`writer`), người tra cứu (`researcher`), phân tích dữ liệu (`data-analyst`), biên dịch (`translator`), thao tác máy tính (`operator`) |
| Phần mềm | Phân tích (`analyzer`), kiến trúc (`architect`), lập trình (`dev`), viết tài liệu (`doc-writer`) |
| Kiểm tra | Soát bài (`reviewer`), kiểm chứng thông tin (`fact-checker`), QA (`qa`), soát kỹ thuật (`tqa`), xác nhận cuối (`verifier`) |
| Bản thân đội | Trưởng nhóm (`leader`), người ghi nhớ (`context-keeper`) |

**Thêm vai trò.** Ở trang *Đội ngũ*, nói bạn cần ai rồi bấm **Nhờ tạo**; trưởng nhóm chọn quyền, skill và kết nối phù hợp. Hoặc bấm **Tự viết**. Khi nhiệm vụ cần, trưởng nhóm cũng tự tạo. Vai trò được giữ lại cho lần sau.

**Ngày càng tốt hơn.** Sau một nhiệm vụ không suôn sẻ, trưởng nhóm nâng cấp vai trò. Mọi bản cũ được giữ; bấm *Dùng lại* để quay về.

**Thêm quyền thì phải được bạn đồng ý.** Khi trưởng nhóm muốn cho một vai trò có sẵn nhiều quyền hơn trước, bạn nhận được một đề xuất để quyết định.

Một vai trò gồm những gì:

| Mục | Nghĩa |
|---|---|
| `access` | `read`: chỉ xem. `verify`: chạy thử trong một bản sao rồi bỏ. `write`: được sửa tệp |
| `gate` | Chấm việc của người khác và được trả lại |
| `harnesses` | Các CLI theo thứ tự ưu tiên. Khi chúng hết hạn mức thì CLI khác làm thay |
| `difficulty` | Việc của vai trò này thường khó đến đâu: `easy` (dễ), `normal` (vừa), `hard` (khó), `hardest` (khó nhất). Dùng khi trưởng nhóm không chấm độ khó |
| `models`, `efforts`, `effort` | Chỉ ghi khi vai trò này luôn cần đúng như vậy: mô hình cho từng CLI, mức suy nghĩ cho từng CLI hoặc cho tất cả |
| `skills`, `mcps`, `plugins` | Những gì được dùng từ kho công cụ |
| `tools` | Chỉ được dùng các công cụ này |
| `deny` | Không được dùng các công cụ này |
| `paths` | Chỉ được sửa các tệp này: `bao-cao.md`, `docs/`, `**/*.md` |

**Quy tắc công cụ** viết giống nhau cho mọi CLI: `shell`, `shell(git *)`, `edit`, `edit(docs/*)`, `read`, `web`, `skill`, `mcp:SERVER`, `mcp:SERVER/CÔNG_CỤ`.

```bash
rolica role list
rolica role show writer
rolica role save writer --difficulty hard --deny web
rolica role save writer --models claude=opus --efforts claude=high
rolica role history writer
rolica role revert writer 1
rolica role remove nguoi-soan-giao-an
```

Mỗi vai trò là một tệp trong thư mục `roles` của [thư mục cài đặt](#tệp-sao-lưu-cập-nhật-gỡ-bỏ), nên bạn có thể tự viết hoặc chia sẻ. Hãy viết bằng tiếng Anh vì agent làm việc bằng tiếng Anh; viết trên giao diện thì Rolica tự dịch:

```markdown
+++
name = "lesson-planner"
title = "Lesson planner"
description = "Plans school lessons for one class hour, step by step. Not for grading or translating."
access = "write"
harnesses = ["claude", "codex"]
skills = ["lesson-format"]
deny = ["shell(*)"]
paths = ["**/*.md"]

[models]
claude = "opus"
+++

## Mission
Plan lessons that a new teacher can follow without help.

## Method
1. Read what the class has done so far.
2. Write the plan, with a time for every step.

## Quality bar
- Every step has a goal and a time.

## Limits
- No grading.
```

Phần `description` quan trọng nhất vì trưởng nhóm dựa vào đó để chọn người: hãy nói khi nào nên dùng và khi nào không.

## Kho công cụ: skill, MCP server, plugin

| Loại | Là gì |
|---|---|
| **Skill** (*kỹ năng*) | Bản hướng dẫn làm một việc theo cách của bạn |
| **MCP server** (*kết nối*) | Đường nối tới một ứng dụng hay dịch vụ: trình duyệt, Notion, GitHub, tệp… |
| **Plugin** (*gói mở rộng*) | Một gói có thể chứa skill, lệnh, agent và MCP server |

Cài một lần, CLI nào cũng dùng được. Ở trang **Kho công cụ**, bạn tìm kiếm hoặc dán một nguồn:

| Nguồn | Ví dụ |
|---|---|
| GitHub | `anthropics/skills`, hoặc địa chỉ một thư mục trong kho mã |
| npm, PyPI | `npm:@playwright/mcp`, `pypi:mcp-server-fetch` |
| MCP server trên web | `https://mcp.notion.com/mcp` |
| Danh bạ MCP | `mcp:TÊN`, như kết quả tìm kiếm hiện ra |
| Lệnh chép từ tài liệu | `npx -y GÓI`, `uvx GÓI`, `claude mcp add TÊN -- …` |
| Trên máy bạn | thư mục, tệp hoặc tệp zip |
| Cấu hình | đoạn JSON mà hầu hết trang giới thiệu server đều có |

Trước khi cài, bạn được xem trong đó có gì và nó sẽ chạy gì. Chỉ cài những gì đến từ nơi bạn tin.

**Cài xong là thử ngay.** Rolica tải chương trình còn thiếu (Node.js, uv), tải thư viện mà plugin liệt kê, rồi chạy thử một lần trong giới hạn an toàn. Trên thẻ của món đó hiện một trong các kết quả:

| Kết quả | Bạn làm gì |
|---|---|
| Đã chạy được | Trao cho vai trò cần dùng |
| Còn một bước cho bạn | Nhập khoá |
| Cần bạn đăng nhập | Bấm đăng nhập; trang của dịch vụ sẽ mở ra. Server nằm trong plugin cũng vậy |
| Có cách sửa đang chờ bạn đồng ý | Xem lệnh trước và sau khi sửa, rồi chọn *Sửa và thử lại* hoặc *Không* |
| Chưa dùng được | Đọc lý do. Trưởng nhóm không trao món này cho ai |

"Chạy được" không có nghĩa là "an toàn".

**AI đọc hướng dẫn.** Trước khi cài, bấm *Cho AI đọc hướng dẫn* để biết món đó làm gì, cần khoá nào, lấy ở đâu và có gì phải cẩn thận. Khi một server không khởi động được, AI đọc lỗi và gợi ý cách sửa, nhiều nhất hai lần. AI chỉ đọc: nó không chạy gì, không thấy khoá của bạn, và không đổi được sang chương trình hay gói khác. Việc này dùng một ít lượt của tài khoản AI. Tắt bằng `rolica settings set read_guides false`.

**Cách đã cài.** Món nào cài xong và chạy được thì Rolica ghi lại các bước: phiên bản, chương trình cần có, tên các khoá, chỗ đã sửa và lỗi đã gặp. Lần sau cài lại, Rolica làm theo đúng cách đó. Xem ở nút *Cách đã cài*. Khoá không được ghi, chỉ ghi tên của khoá.

```bash
rolica store search notion
rolica store look anthropics/skills                     # chỉ xem, chưa cài
rolica store add anthropics/skills --names pdf xlsx     # chỉ lấy những mục này
rolica store add npm:@playwright/mcp
rolica store read npm:@playwright/mcp                   # cho AI đọc hướng dẫn, chưa cài
rolica store check playwright-mcp                       # kiểm tra lại xem có chạy được không
rolica store fix playwright-mcp                         # đồng ý với cách sửa; thêm --no để từ chối
rolica store recipes                                    # cách đã cài từng món
rolica store forget playwright-mcp                      # quên cách đó
rolica store try playwright-mcp                         # chạy thử và liệt kê công cụ
rolica store tune playwright-mcp --tools browser_navigate browser_click
rolica store set github GITHUB_TOKEN=…                  # khoá nó cần
rolica store login notion                               # đăng nhập trên web
rolica store update                                     # cập nhật tất cả, hoặc ghi một tên
rolica store remove playwright-mcp
rolica store list
```

**Ai được dùng.** Chỉ vai trò được trao mới dùng được. Bấm *Trao cho…* ở trang của món đó, để trưởng nhóm tự quyết, hoặc:

```bash
rolica role save researcher --mcps playwright-mcp
```

Danh sách này thay cho danh sách cũ của vai trò, nên hãy ghi đủ mọi thứ nó cần có.

**Khoá** nằm lại trên máy này. Agent dùng server thông qua Rolica và không thấy khoá.

**Skill của riêng bạn:** bấm *Viết kỹ năng* trên giao diện, hoặc:

```bash
rolica skill save mau-bao-gia "Khi soạn báo giá cho khách hàng" "Dùng khổ A4. Ghi ngày ở đầu trang, tổng tiền ở cuối, và luôn ghi báo giá có hiệu lực trong bao lâu."
rolica skill show mau-bao-gia
```

**Cập nhật tất cả** hỏi lại từng nơi đã lấy về, và chỉ tải những gì thật sự đổi.

`store search` tìm cả trong các danh sách ở cài đặt `marketplaces`; bạn có thể thêm kho của nhóm mình vào đó.

## Hook: việc tự động

Hook làm một việc khi có sự kiện, và có tác dụng như nhau với mọi CLI. Trên giao diện: *Kho công cụ*, mục *Việc tự động*. Mỗi hook làm đúng một trong ba điều:

- `--run`: chạy một lệnh trên máy. Lệnh nhận sự kiện dạng JSON ở đầu vào
- `--url`: gửi sự kiện dạng JSON tới một địa chỉ web
- `--text`: nhắc agent một câu (chỉ với `task.before` và `tool.after`)

| Sự kiện | Khi nào | Từ chối được |
|---|---|---|
| `mission.proposed` | có kế hoạch chờ bạn | |
| `mission.approved` | bạn đã duyệt kế hoạch | |
| `mission.review` | đội đã làm xong | |
| `merge.before` | trước khi kết quả vào dự án | có |
| `mission.merged` | kết quả đã vào dự án | |
| `mission.undone` | bạn đã hoàn tác | |
| `mission.cancelled` | nhiệm vụ bị huỷ | |
| `task.before` | trước khi giao việc cho agent | có |
| `task.done` | một việc đã xong | |
| `task.blocked` | một việc bị kẹt | |
| `tool.before` | trước mỗi lần dùng công cụ | có |
| `tool.after` | sau mỗi lần dùng công cụ | |
| `question` | trưởng nhóm hỏi bạn | |
| `quota` | một CLI đã hết hạn mức | |

Ở sự kiện từ chối được, lệnh trả mã thoát 2 để từ chối, và những gì nó in ra đầu ra lỗi là lý do agent nghe thấy.

```bash
# Không ai được xoá tệp
rolica hook save tool.before --name khong-xoa --tool 'shell(rm *)' --run "echo 'Không được xoá tệp' >&2; exit 2"

# Báo cho ứng dụng khác khi có kết quả
rolica hook save mission.review --name bao-toi --url https://example.com/hook

# Nhắc người viết trước mỗi việc
rolica hook save task.before --name lich-su --role writer --text "Always address the reader politely."

rolica hook list
rolica hook test khong-xoa
rolica hook remove khong-xoa
```

Thu hẹp phạm vi bằng `--tool`, `--role`, `--project`, `--cli`, và đặt giới hạn giây bằng `--timeout`. Lưu lại cùng tên thì bản mới thay bản cũ. Muốn tắt tạm trong terminal, hãy lưu lại đầy đủ hook đó và thêm `--off`.

JSON gồm `event`, `project`, `role`, `cli`; với công cụ thì có thêm `tool`, `on` (lệnh hoặc tệp) và `input`.

## Đề xuất và quy tắc chung

**Đề xuất.** Trưởng nhóm không tự cho mình thêm quyền được. Khi muốn cài công cụ, nới quyền một vai trò, thêm hook hoặc quy tắc chung, nó gửi đề xuất lên *Trang chủ* để bạn quyết định:

```bash
rolica proposal list
rolica proposal accept MÃ
rolica proposal decline MÃ
```

**Quy tắc chung** được mọi người đọc trước khi bắt đầu, ở *Cài đặt*, mục *Quy tắc chung cho cả đội*:

```bash
rolica rules set "Luôn lịch sự. Giao tài liệu ở định dạng Word."
rolica rules show
```

`rules set` thay toàn bộ quy tắc cũ.

## Ngôn ngữ, cỡ chữ, phông chữ

Giao diện, thông báo và terminal có tiếng Việt (mặc định), Anh, Trung, Tây Ban Nha, Hindi, Pháp, Bồ Đào Nha, Nga, Nhật, Đức, Hàn và Indonesia.

Các agent luôn làm việc với nhau bằng tiếng Anh vì như vậy tốn ít token nhất. Trưởng nhóm nói chuyện với bạn bằng ngôn ngữ của bạn. Báo cáo và ghi chú có biểu tượng dịch; bật *Tự dịch những gì đội viết* thì mọi thứ hiện sẵn bản dịch. Việc dịch do một model nhỏ trong các tài khoản của bạn làm, và không câu nào bị dịch hai lần.

```bash
rolica settings set language vi          # vi en zh es hi pt ru ja fr de ko id
rolica settings set text_size 140        # từ 70 đến 250 phần trăm
rolica settings fonts                    # phông trên máy hiện được ngôn ngữ của bạn
rolica settings set font "Noto Sans"     # hoặc standard, system, serif, mono
rolica settings set auto_translate true
rolica text translate "Good morning" --to vi
```

Nền sáng hay tối chọn ở *Cài đặt*, mục *Màn hình*. Ở 100% chữ thường cao 14 điểm ảnh và chữ nhỏ nhất là 12.

## Khung bên và phím tắt

Kéo mép của một khung để đổi cỡ: thanh bên, khung trò chuyện cạnh sơ đồ, chi tiết của một việc, phần *Thời gian* và *Trao đổi trong đội* bên dưới, danh sách tệp của kết quả. Rolica nhớ cỡ đó cho lần mở sau. Bấm đúp vào mép để về cỡ thường. Kéo thanh bên thật hẹp thì nó thu lại còn biểu tượng.

| Phím | Để làm gì |
|---|---|
| Ctrl K | Tìm cuộc trò chuyện, hoặc gõ việc muốn làm |
| Ctrl Shift O | Cuộc trò chuyện mới |
| Alt ↑, Alt ↓ | Cuộc trò chuyện trước, sau |
| Ctrl B | Thu gọn hoặc mở thanh bên |
| Ctrl , | Cài đặt |
| Ctrl / | Bảng phím tắt |
| Esc | Đóng thứ đang nằm trên cùng |
| Enter, Shift Enter | Gửi, xuống dòng |
| ↑ trong ô trống | Lấy lại tin nhắn cuối của bạn |

Trên macOS dùng Cmd thay Ctrl. Bấm chuột phải vào một cuộc trò chuyện để mở các thao tác, bấm đúp để đổi tên.

## Terminal

Khi cài, `rolica` và phần gợi ý lệnh được thêm vào các shell bạn có: bash, zsh, fish, Nushell, tcsh, ksh, elvish, xonsh, PowerShell và cmd. Sau đó hãy mở cửa sổ terminal mới.

Mọi thứ làm được trên giao diện đều có lệnh: `rolica NHÓM VIỆC`. `--help` giải thích từng lệnh, `--json` in kết quả để dùng trong tập lệnh.

| Lệnh | Để làm gì |
|---|---|
| `rolica`, `rolica up` | Chạy ngầm và mở giao diện. `up --no-open` chỉ in liên kết |
| `rolica status`, `rolica doctor` | Tình trạng hiện tại; kiểm tra máy |
| `rolica stop` | Tắt Rolica |
| `rolica serve` | Chạy ngay trong cửa sổ terminal này thay vì chạy ngầm |
| `rolica setup`, `rolica login` | Cài và đăng nhập |
| `rolica chat` | Trò chuyện với trưởng nhóm |
| `rolica question`, `mission`, `task`, `run` | Theo dõi và điều khiển công việc |
| `rolica project`, `files` | Dự án; xem các thư mục |
| `rolica role`, `store`, `skill`, `hook` | Đội ngũ và công cụ |
| `rolica cli` | CLI, hạn mức, model |
| `rolica proposal`, `rules`, `settings`, `text` | Đề xuất, quy tắc, cài đặt, dịch |
| `rolica backup now`, `rolica restore` | Sao lưu và lấy lại dữ liệu |
| `rolica update`, `rolica uninstall` | Lên bản mới nhất; gỡ Rolica khỏi máy |
| `rolica mcp` | Cầu nối cho Claude Code |
| `rolica completions SHELL` | In phần gợi ý lệnh cho một shell |

**Trò chuyện trong terminal:** `rolica chat` mở một cuộc mới, `rolica chat --continue` nói tiếp cuộc gần nhất; thêm `--project Shop` để chọn dự án. Câu hỏi, kế hoạch và kết quả hiện ngay ở đó. Gõ `duyệt` hoặc `bỏ` với kế hoạch, `nhận` với kết quả, một con số để chọn câu trả lời, hoặc viết điều cần đổi. `/exit` để thoát, đội vẫn làm tiếp.

## Dùng Claude Code làm trưởng nhóm

Bạn có thể dẫn dắt đội từ phiên Claude Code của chính mình:

```bash
claude mcp add --scope user rolica -- rolica mcp
```

Sau đó nói với Claude Code: "dẫn dắt dự án này bằng Rolica". Nó lập kế hoạch và giao việc. Duyệt kế hoạch và nhận kết quả vẫn là việc của bạn, trên giao diện hoặc bằng `rolica mission`.

Nó làm trong một cuộc trò chuyện riêng; các cuộc khác của dự án vẫn do trưởng nhóm có sẵn dẫn dắt. Muốn trả cuộc trò chuyện ấy lại cho trưởng nhóm có sẵn, bấm nút lấy lại quyền trong cuộc trò chuyện, hoặc gõ `rolica chat release --project Shop`. Việc này cũng tự diễn ra sau mười phút im lặng.

## Mọi cài đặt

Trên giao diện ở mục *Cài đặt*, hoặc:

```bash
rolica settings show
rolica settings set max_agents 6
rolica settings set max_agents            # không ghi giá trị: về mặc định
rolica settings set marketplaces '["anthropics/skills","nhom-toi/skills"]'
```

| Cài đặt | Mặc định | Nghĩa |
|---|---|---|
| `language` | `vi` | Ngôn ngữ của giao diện và terminal |
| `text_size`, `font` | `100`, `standard` | Cỡ chữ theo phần trăm, phông chữ |
| `auto_translate`, `translator` | `false`, tự chọn | Tự dịch những gì đội viết; ai dịch, ví dụ `claude:haiku` |
| `notify` | `true` | Thông báo khi cần bạn quyết định |
| `max_agents` | `4` | Số agent làm cùng lúc, tính cho mọi nhiệm vụ |
| `leader_harnesses` | claude, codex, copilot, opencode, agy | CLI cho trưởng nhóm, theo thứ tự |
| `archive_when_taken` | `false` | Tự cất cuộc trò chuyện sau khi bạn đã nhận kết quả |
| `archive_after_days` | `0` | Tự cất sau bấy nhiêu ngày không có tin mới; `0` là không bao giờ |
| `quota_reserve_percent` | `95` | Dùng tới mức này thì không giao thêm việc cho tài khoản đó |
| `learn_roles` | `true` | Nâng cấp vai trò sau nhiệm vụ khó khăn |
| `max_attempts` | `3` | Số lần thử khi một việc thất bại |
| `max_review_rounds` | `3` | Số vòng sửa trước khi hỏi trưởng nhóm |
| `max_extra_tasks` | `8` | Số việc trưởng nhóm được thêm vào kế hoạch đã duyệt |
| `run_timeout_minutes` | `90` | Thời gian dài nhất cho một lượt làm |
| `idle_timeout_minutes` | `20` | Thời gian im lặng dài nhất của agent |
| `check_timeout_minutes` | `20` | Thời gian dài nhất cho một lệnh kiểm tra |
| `external_leader_timeout_minutes` | `10` | Trưởng nhóm bên ngoài im lặng bao lâu thì bị thay |
| `min_free_mb` | `500` | Đĩa còn ít hơn mức này thì không giao việc |
| `home_folder` | `Rolica` | Nơi đặt dự án mới và việc chung |
| `marketplaces` | hai danh sách của Anthropic | Các danh sách kho công cụ tìm trong đó |
| `read_guides` | `true` | Cho AI đọc hướng dẫn trong kho công cụ và gợi ý cách sửa món chưa chạy được |
| `official_only` | `true` | Chỉ chạy CLI chưa bị sửa |
| `hidden_paths` | khoá, trình duyệt, kho mật khẩu… | Nơi agent không bao giờ được đọc. Đặt giá trị mới là thay cả danh sách |
| `cache_dirs` | cache của các trình quản lý gói | Thư mục khác mà agent được ghi |
| `pass_env` | không có | Biến môi trường vẫn được chuyển dù trông giống khoá |
| `allow_unsandboxed` | `false` | Vẫn làm khi máy không giới hạn được agent. **Kém an toàn hơn** |
| `key_in_file` | `false` | Giữ khoá của kho đăng nhập trong tệp. **Kém an toàn hơn** |
| `port` | `4747` | Cổng của giao diện, có tác dụng sau khi mở lại |
| `harness.TÊN.…` | | `enabled`, `picks`, `model`, `max_parallel`, `on_request`, `max_access` và các mục khác cho từng CLI |

## An toàn

**Bạn quyết định:** kế hoạch, kết quả, câu trả lời, và mọi lần thêm quyền. Không agent nào làm thay được, kể cả trưởng nhóm.

**Hệ điều hành bảo đảm:**

| | Chỉ ghi được trong bản sao của mình | Không đọc được khoá, mật khẩu |
|---|---|---|
| Linux, kernel 5.13 trở lên | có | có |
| macOS | có | có |
| Windows 10 trở lên | có | có |

`rolica doctor` thử thật điều này trên máy bạn. Máy không làm được thì đội không làm việc, trừ khi bạn bật `allow_unsandboxed`.

**Cần biết:**

- Thư mục mà kế hoạch ghi là thay đổi trực tiếp thì bị đổi ngay, và Rolica không hoàn tác được. Hãy chép riêng những gì quan trọng trước.
- Mạng không bị chặn. Agent có thể gửi ra ngoài những gì nó đọc được, nên đừng dùng Rolica với mã nguồn bạn không tin.
- Agent ghi được vào thư mục của chính CLI nó dùng, vì CLI phải tự làm mới đăng nhập.
- Quy tắc công cụ và hook là quy ước làm việc, không phải hàng rào. Hàng rào là hệ điều hành.

**Riêng trên Windows:**

- Rolica giữ một bản Git riêng cho agent, khoảng 300 MB.
- Khi một agent làm trực tiếp trong một thư mục của bạn, các agent khác đang chạy lúc đó cũng vào được thư mục ấy.
- Agent thấy tên các tệp nằm ngay trong thư mục dự án gốc, nhưng không đọc được nội dung.

Giao diện chỉ mở được trên máy này, bằng liên kết dùng một lần.

## Tệp, sao lưu, cập nhật, gỡ bỏ

`rolica doctor` in ra cả hai thư mục trên máy bạn.

| | Cài đặt | Dữ liệu |
|---|---|---|
| Linux | `~/.config/rolica` | `~/.local/share/rolica` |
| macOS | `~/Library/Application Support/rolica` | cùng thư mục đó |
| Windows | `%APPDATA%\rolica` | `%LOCALAPPDATA%\rolica` |

| Trong thư mục cài đặt | Nội dung |
|---|---|
| `config.toml` | Cài đặt |
| `roles/` | Vai trò của bạn, và bản bạn sửa từ vai trò có sẵn |
| `skills/`, `mcps.toml`, `store.toml` | Kho công cụ |
| `hooks.toml` | Hook |
| `context.md` | Quy tắc chung cho mọi agent |

Đặt biến `ROLICA_HOME` để gom tất cả vào một thư mục bạn chọn, và `ROLICA_PORT` để dùng cổng khác.

**Sao lưu.** Rolica tự sao lưu dữ liệu mỗi giờ và mỗi lần tắt. `rolica backup now` sao lưu ngay. Nếu dữ liệu bị hỏng, gõ `rolica stop` rồi `rolica restore`; tệp hỏng vẫn được giữ lại.

Trước mỗi lần đổi phiên bản, Rolica còn giữ một bản sao của chương trình, dữ liệu và cài đặt; hai bản gần nhất được giữ lại. `rolica restore --list` liệt kê các bản đó, `rolica restore TÊN` đưa dữ liệu và cài đặt của một bản trở lại. Thêm `--program` để lấy lại cả chương trình của lúc đó. Các bản sao này không chứa đăng nhập; đăng nhập hiện tại được giữ nguyên.

**Cập nhật.** Khi có bản mới, nút *Cập nhật lên …* hiện ở cuối thanh bên và trong *Cài đặt*. Bạn cũng có thể gõ `rolica update` hoặc chạy lại lệnh cài: cả ba cách làm cùng một việc.

- Rolica tắt một lát rồi tự mở lại. Agent đang chạy tạm dừng rồi chạy tiếp; nút cập nhật nói trước có mấy việc. Cửa sổ tự tải bản mới, tin nhắn bạn đang viết vẫn còn.
- Nếu tệp tải về bị hỏng, ổ đĩa đầy hoặc bản mới không khởi động được, bản cũ tự trở lại cùng dữ liệu và bạn được báo lý do. Mất điện giữa chừng thì lần mở sau tự làm nốt hoặc quay lại.
- Đã là bản mới nhất thì không tải gì. `rolica update --again` cài lại bản đó. Bản cũ hơn không bao giờ thay bản mới hơn.

Cửa sổ đang mở từ bản 1.0.1 thì phải tự tải lại sau khi cập nhật.

**Gỡ bỏ.** Bấm *Cài đặt › Gỡ…*, hoặc gõ `rolica uninstall`. Trên Windows, Rolica cũng có trong *Settings › Apps*. Trước tiên bạn thấy các kết quả chưa nhận và việc còn dở, rồi chọn:

| | Giữ dữ liệu của tôi | Xoá hết |
|---|---|---|
| Chương trình, biểu tượng, các dòng trong tệp shell, gợi ý lệnh | gỡ | gỡ |
| Cuộc trò chuyện, cài đặt, đăng nhập, lịch sử hoàn tác, các trợ lý Rolica đã tải | còn; cài lại Rolica là dùng tiếp | xoá, cùng mọi bản sao lưu |
| Bản sao làm việc của Rolica trong dự án | còn | gỡ |
| Dự án, thư mục `~/Rolica`, đăng nhập riêng của các trợ lý | không đụng tới | không đụng tới |

Nhánh `rolica/…` có phần việc bạn chưa gộp thì vẫn ở lại trong dự án, và Rolica kể tên các nhánh đó.

Trong tập lệnh: `rolica uninstall --yes --keep-data` hoặc `--delete-data`. `--dry-run` chỉ cho xem những gì sẽ bị gỡ.

## Khi có trục trặc

Hãy bắt đầu bằng `rolica doctor`: nó nói thiếu gì và lệnh nào khắc phục.

| Bạn thấy | Cách xử lý |
|---|---|
| Không tìm thấy lệnh `rolica` | Mở cửa sổ terminal mới. Trên Linux và macOS, thử `~/.local/bin/rolica` |
| *Mở Rolica từ biểu tượng của nó* | Trang chưa được vào. Gõ `rolica`, hoặc bấm biểu tượng |
| CLI đòi đăng nhập | *Tài khoản AI*, *Đăng nhập*, hoặc `rolica login TÊN` |
| Tài khoản tạm hết lượt | Chờ tới giờ được ghi ở đó, hoặc đăng nhập CLI khác. *Thử lại ngay* để hỏi lại |
| CLI bị từ chối vì không chính chủ | *Cài bản chính chủ*, hoặc `rolica setup install TÊN` |
| Máy không giữ được đội trong thư mục làm việc | Cập nhật hệ điều hành. Đường cùng là `rolica settings set allow_unsandboxed true`, kém an toàn hơn |
| Một việc bị kẹt | Đọc lý do, thêm chỉ dẫn, bấm *Làm lại*, hoặc hỏi trưởng nhóm |
| Không có việc mới nào chạy | Xem có đang *Tạm dừng*, có kế hoạch hay câu hỏi chờ bạn, đĩa đầy, hoặc hết hạn mức |
| Cổng đã có chương trình khác dùng | `ROLICA_PORT=4800 rolica`, hoặc đổi `port` trong `config.toml` |
| macOS hoặc Windows cảnh báo về chương trình | Vì chưa có chữ ký. Cài bằng lệnh trong README thì tệp không bị trình duyệt đánh dấu |

Vẫn chưa được? Mở một [issue](https://github.com/kaika-labs/rolica/issues) kèm kết quả của `rolica doctor`. Nhớ xoá những gì riêng tư trước.
