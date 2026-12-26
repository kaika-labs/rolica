# Kế hoạch: chọn model và mức suy nghĩ cho mọi CLI

Người dùng duyệt ngày 2026-12-26, và cùng ngày yêu cầu thêm: chọn được cả phiên bản của model. Xong việc thì chuyển phần còn giá trị vào `docs/design.md` và xoá file này.

## Đã kiểm tra trên máy này (không tốn hạn mức)

- **Claude Code 2.1.358**: gửi `{"type":"control_request","request_id":"1","request":{"subtype":"initialize"}}` vào `claude -p --input-format stream-json --output-format stream-json --verbose`; câu trả lời có `models[]` với `value`, `resolvedModel`, `displayName`, `description`, `supportsEffort`, `supportedEffortLevels`, `overflow` (model cũ). 15 model. Mức low, medium, high, xhigh, max; Opus 4.6 không có xhigh, Haiku 4.5 không có mức. Opus 5.6 mặc định **medium**. Rolica ghi cứng 4 tên trong `default_harnesses()` (`src/config.rs`).
- **Codex 0.180.0**: `model/list` có `displayName`, `description`, `supportedReasoningEfforts[].reasoningEffort`, `defaultReasoningEffort`, `isDefault`, `hidden`. Rolica gọi rồi nhưng chỉ giữ tên (`ask_codex`, `src/clis.rs`). Danh mục kèm CLI còn có mức `ultra` ở `gpt-5.6-terra` (ẩn với tài khoản này).
- **OpenCode 1.19.6**: `opencode models --verbose` có `variants` (các mức), `cost`, `limit`. Qua ACP, tuỳ chọn `effort` (`category: thought_level`) chỉ có trong câu trả lời của `session/set_config_option` sau khi đổi model, không có trong `session/new` khi model đầu không có mức. `src/harness/acp.rs` chỉ đọc `session/new` nên **bỏ mức mà không báo**. Sau khi đổi model, mức hiện tại được báo là `low`. Có giá trị `default`.
- **Antigravity 1.6.4**: `configOptions` có `model` (`gemini-helium`, `gemini-4-hydrogen`) và `thought_level` (low, medium, high, xhigh). `agy models` và `availableModels` lại ghép mức vào tên (`gemini-helium-high`). Đặt `model=gemini-helium-low` vẫn được nhận và đổi mức thành low. Đặt riêng `model` rồi `thought_level` cũng được.
- **Copilot 1.0.129**: tài khoản này chỉ có `auto`, không có mức. CLI có `--reasoning-effort` none, minimal, low, medium, high, xhigh, max. Theo tài liệu bên thứ ba (chưa kiểm chứng), ACP có tuỳ chọn `reasoning_effort`.
- **Ultracode**: `--effort ultracode` là xhigh cộng ultracode; `{"ultracode":true}` trong settings giữ nguyên mức đang chọn. Công cụ `Workflow` chỉ hiện ra khi có cả `Workflow` trong `--tools` và `{"enableWorkflows":true}` trong settings (thử trên gói Pro). Còn phải cho phép `Workflow` trong `--allowedTools` vì chạy `dontAsk`. Chưa chạy việc thật.

### Phiên bản
- **Claude Code**: tên ngắn `opus`, `sonnet`, `haiku`, `fable` luôn theo bản mới nhất (`resolvedModel` cho biết đang là bản nào: `opus` là `claude-opus-5-6`). Tên đầy đủ thì cố định bản đó. Đã thử: `claude-opus-5-5` và `claude-opus-4-7` khởi động đúng bản. Danh sách có Opus 5.6, 5.5, 5, 4.8, 4.7, 4.6; Sonnet 5.6, 5.5, 5; Fable 5.2, 5.1, 5; Haiku 5.5, 4.5. Có bản dùng được mà không nằm trong danh sách (tài liệu nêu `claude-sonnet-4-6`). Hậu tố `[1m]` chỉ cần cho bản 4.6.
- **Codex**: mỗi tên là một bản cố định (`gpt-6-luna`, `gpt-5.6-luna`), không có tên "mới nhất".
- **OpenCode**: mỗi tên là một bản cố định; `opencode models --verbose` có `family`, `release_date`, `status`.
- **Antigravity**: `gemini-helium`, `gemini-4-hydrogen`; mỗi dòng model chỉ có một bản. Không nhận bản ngoài danh sách (`gemini-3-flash` bị từ chối).
- **Copilot**: danh sách theo gói của tài khoản; tài khoản này chỉ có `auto`. Bản ngoài danh sách bị từ chối (`gpt-5.6-sol`).
- **Tên sai**: Claude và Codex vẫn khởi động với tên không tồn tại (`claude-nonsense-9`, `gpt-nonsense`), nên không được coi "khởi động được" là "có model". Ba CLI qua ACP báo lỗi ngay khi đặt model.

## Phải làm

### 1. Biết đúng CLI có gì
- `HarnessState.models` từ danh sách tên thành danh sách có: tên để gọi, tên hiển thị, dòng model (Opus, Luna…), phiên bản, có phải tên luôn theo bản mới nhất và nó đang là bản nào, mô tả, các mức, mức mặc định, có phải bản cũ không. Dữ liệu cũ (mảng chuỗi) vẫn đọc được.
- Lấy từ chính CLI như trên. Danh sách `models` ghi trong cấu hình chỉ dùng khi CLI không trả lời.
- Dòng model và phiên bản lấy từ trường CLI cho (`resolvedModel`, `family`), không có thì đọc từ tên. Không đọc chắc được thì hiện nguyên tên như một model riêng, không đoán.
- Antigravity: gộp thành model gốc kèm mức. Cấu hình, vai trò và việc cũ ghi `gemini-helium-high` được hiểu là model cộng mức.
- `src/translate.rs` (`small`, `one_answer`) phải tiếp tục chọn model nhỏ nhất và mức thấp nhất sau khi gộp tên.
- `learn_models` / `offers` / `refused` làm việc với dạng mới.

### 2. Đặt đúng model và mức
- ACP: đọc lại `configOptions` từ mỗi câu trả lời `set_config_option`; đặt model trước, mức sau. Tìm mức theo `category: thought_level`, dự phòng theo id `effort`, `reasoning_effort`, `thought_level`.
- Mức mà model không có: dùng mức gần nhất thấp hơn, và ghi một thông báo. Không bao giờ bỏ qua trong im lặng.
- `Run` ghi mức đã yêu cầu và mức thật sự dùng (nếu CLI nói), hiện ở chi tiết việc.
- `Role::check` không còn giới hạn ở low, medium, high.

### 3. Danh sách model của người dùng
- Mỗi CLI có `picks`: các dòng gồm model, mức, độ khó (`easy`, `normal`, `hard`, `hardest`). Một độ khó có thể có nhiều dòng; dòng đầu là lựa chọn chính, các dòng sau để leader chọn hoặc dùng khi dòng đầu hết hạn mức riêng của model.
- **Phiên bản**: chọn dòng model, rồi phiên bản, rồi mức. Claude có thêm "Luôn dùng bản mới nhất (đang là 5.6)"; các CLI khác chỉ có bản cụ thể vì chính chúng không có tên "mới nhất". Hai bản của cùng một dòng dùng được trong hai dòng khác nhau của `picks`. Mức hiện theo đúng phiên bản đã chọn; đổi bản mà mức cũ không còn thì hạ về mức gần nhất và nói cho người dùng.
- `picks` ghi đúng tên mà CLI nhận (`opus` hoặc `claude-opus-5-5`), nên `model = "opus"` cũ vẫn là "luôn mới nhất".
- **Gõ tay một bản** không có trong danh sách: chỉ cho Claude và Codex, ghi "chưa xác nhận" cho đến khi có lượt chạy thành công. Ba CLI kia chỉ cho chọn trong danh sách.
- **Bản đã chọn không còn**: giữ nguyên cài đặt, đánh dấu ở trang tài khoản, tạm dùng bản mới nhất cùng dòng (không có thì dòng `picks` gần nhất) và thông báo. Danh sách tạm thời không lấy được thì không coi là bản đã mất.
- Chưa đặt gì: Rolica tự gợi ý từ dữ liệu của CLI. `harness.X.model` cũ được giữ cho độ khó `normal`. CLI chỉ có một model thì các độ khó khác nhau ở mức suy nghĩ, nếu có.
- Độ khó không có dòng nào: dùng dòng gần nhất.
- Sửa được ở trang tài khoản (`ui/src/Accounts.svelte`) và ở terminal, qua `ACTIONS`.

### 4. Leader chọn theo độ khó
- Việc trong `propose_plan` và `add_tasks` có `difficulty` (bắt buộc) và `effort` (tuỳ chọn). `retry_task` đổi được độ khó.
- Thứ tự quyết định: người dùng chọn cho việc đó, rồi leader chỉ đích danh (chỉ trong `picks`, sai thì báo lỗi cho leader kèm danh sách), rồi model ghi riêng ở vai trò, rồi độ khó qua `picks`.
- Chuyển sang CLI khác thì giữ độ khó, không mang theo tên model của CLI cũ.
- `project_overview` cho leader thấy `picks` của từng CLI, kèm phiên bản, không phải toàn bộ danh sách bị cắt ở 500 ký tự.
- `assets/roles/leader.md` mục 7: tiêu chí chấm từng độ khó, viết bằng tiếng Anh, ngắn.
- Vai trò `leader` và `architect`: thay `claude = "opus"` bằng độ khó mặc định `hard`, để đúng với mọi CLI. Người dùng chọn riêng được cho trưởng nhóm.

### 5. Giao diện
- Thẻ kế hoạch: mỗi việc hiện độ khó, CLI, model, phiên bản, mức. Đổi được trước khi duyệt (`Step.svelte`, `mission.assign`).
- Trang vai trò: độ khó mặc định, model, phiên bản và mức cho từng CLI, chỉ hiện mức mà bản đó có.
- Bản cũ nằm trong phần phiên bản, không làm dài danh sách model. Lượt chạy hiện phiên bản thật sự dùng (`used_model`), kể cả khi chọn "luôn mới nhất".
- Dùng được ở khung hẹp, bằng bàn phím, và khi bấm lần thứ hai.

### 6. Ultracode
- Là lựa chọn riêng cho Claude với model có xhigh, tắt sẵn. Chỉ chạy khi người dùng thêm vào `picks` hoặc chọn cho một việc. Leader không tự bật ngoài hai trường hợp đó.
- Khi bật: thêm `Workflow` vào `--tools` và `--allowedTools`, thêm `enableWorkflows` và `ultracode` vào settings của lượt chạy. Khi tắt: không có công cụ này.
- Agent con vẫn ở trong sandbox và qua hook của Rolica, đúng quyền của vai trò: kiểm chứng, không suy đoán. Lượt chạy không được kết thúc hay bị coi là đứng im khi workflow còn chạy. Dừng việc thì agent con cũng dừng.
- Giao diện nói rõ tốn hạn mức hơn nhiều.
- `ultra` của Codex: cùng cách đối xử, chỉ hiện khi tài khoản có.

### 7. Kiểm chứng
- Kiểm thử đơn vị cho: đọc danh sách của từng CLI (mẫu lấy từ câu trả lời thật), đổi độ khó ra model, hạ mức, tách dòng model và phiên bản, bản đã chọn bị mất, đọc dữ liệu cũ.
- `src/fake.rs`: có CLI giả chỉ báo mức sau khi đổi model, để giữ lỗi OpenCode không quay lại.
- `tests/mock_model.py` ghi lại model và mức trong yêu cầu. Bản chính hãng của Claude, Codex, OpenCode, Copilot phải gửi đúng ít nhất hai mức khác nhau, và hai phiên bản khác nhau của cùng một dòng ở Claude và Codex. CLI nào không cho kiểm bằng cách này thì ghi rõ lý do.
- Antigravity: đọc lại trạng thái phiên sau khi đặt.
- Một nhiệm vụ trọn vẹn với CLI giả có việc dễ và việc khó: chạy bằng hai lựa chọn khác nhau. Có thêm trường hợp hết hạn mức và chuyển CLI.
- Mở bản sao cấu hình và dữ liệu của 1.0.1.
- Hạn mức thật: chỉ một việc nhỏ có ultracode trên Claude. Không dùng Copilot và Codex thật.
- Cập nhật mọi file `lang/*.json`, `docs/guide.md`, `docs/guide.vi.md`, `docs/design.md`.
