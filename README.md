<div class="hero">
<img src="NeoUnikey.png" alt="Biểu tượng NeoUnikey" width="88" height="88">
<div>
<h1>NeoUnikey</h1>
<p>NeoUnikey là bộ gõ tiếng Việt cho Windows 10 và Windows 11 bản 64-bit. Chương trình viết lại UniKeyNT 4.6 RC2 bằng Rust.</p>
</div>
</div>

Đọc [hướng dẫn sử dụng](https://joshrye.github.io/neounikey/manual/), xem [phím nóng](#phim-nong), hoặc [biên dịch từ mã nguồn](#bien-dich-tu-ma-nguon).

---

## Tính năng

- Chương trình chạy từ một tệp thực thi `neounikey.exe` duy nhất, không cần cài đặt và không kèm phông chữ.
- Giao diện dùng chuẩn DPI cao Per-Monitor V2 và đổi màu theo chế độ sáng hoặc tối của Windows.
- NeoUnikey hỗ trợ 6 kiểu gõ: Telex, Telex giản lược, VNI, VIQR, Microsoft VI Layout và Tự định nghĩa lưu trong `keymap.txt`.
- NeoUnikey hỗ trợ 17 bảng mã gõ. Unicode là mặc định. Chế độ nhập Unicode trực tiếp giữ nguyên nội dung clipboard, trừ khi bạn bật tùy chọn Luôn sử dụng clipboard cho unicode hoặc gõ trong cửa sổ GTK `gdkWindow`.
- Bảng gõ tắt lưu tối đa 8192 mục theo chuẩn UTF-8 trong `ukmacro.txt` và có tùy chọn tự động viết hoa theo chữ gõ tắt.
- NeoUnikey kiểm tra chính tả tiếng Việt và khôi phục từ không hợp lệ về phím gốc.
- Khi bạn bật Bật/Tắt theo từng ứng dụng, NeoUnikey ghi nhớ riêng chế độ tiếng Việt hoặc tiếng Anh cho từng ứng dụng.
- Công cụ chuyển mã chuyển văn bản trong clipboard, tệp `.txt` và tệp `.rtf` giữa 15 bảng mã nguồn và 16 bảng mã đích. Khi chuyển tệp `.rtf`, công cụ giữ nguyên bảng màu và bảng kiểu, đồng thời cập nhật phông chữ, `\fcharset` và `\ansicpg`.
- NeoUnikey mặc định chạy với quyền admin qua một tác vụ trong Task Scheduler để gõ được trong các cửa sổ chạy quyền admin như Task Manager và Terminal. Bạn tắt tùy chọn này trong Bảng điều khiển.

## Bắt đầu nhanh

1. Tải tệp `.zip` từ [bản phát hành mới nhất](https://github.com/joshrye/neounikey/releases/latest) và giải nén `neounikey.exe` vào một thư mục có quyền ghi.
2. Chạy `neounikey.exe`.
3. Trong Bảng điều khiển, kiểm tra mục Bảng mã đang chọn Unicode và mục Kiểu gõ đang chọn Telex hoặc VNI.
4. Tìm biểu tượng NeoUnikey ở khay hệ thống. Chữ `V` màu đỏ báo chế độ tiếng Việt, còn chữ `E` màu xanh dương báo chế độ tiếng Anh. Nhấp chuột trái vào biểu tượng hoặc nhấn <kbd>Ctrl</kbd>+<kbd>Shift</kbd> để đổi chế độ.
5. Mở Notepad hoặc trình duyệt và gõ `tieengs Vieetj` theo kiểu Telex, hoặc `tie6ng1 Vie6t5` theo kiểu VNI, để ra `tiếng Việt`.

Nhấn Đóng để ẩn Bảng điều khiển xuống khay hệ thống. Chọn Kết thúc trong Bảng điều khiển hoặc menu khay hệ thống để thoát NeoUnikey.

## <a id="phim-nong"></a>Phím nóng

| Phím | Tác dụng |
| --- | --- |
| Phím chuyển, mặc định là <kbd>Ctrl</kbd>+<kbd>Shift</kbd> | Đổi giữa chế độ tiếng Việt và chế độ tiếng Anh |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F1</kbd> | Chọn bảng mã Unicode |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F2</kbd> | Chọn bảng mã TCVN3 (ABC) |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F3</kbd> | Chọn bảng mã VNI Windows |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F4</kbd> | Chọn bảng mã VIQR |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F5</kbd> | Mở Bảng điều khiển |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F6</kbd> | Mở Công cụ chuyển mã |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F9</kbd> | Chuyển mã văn bản trong clipboard |
| Nhấn và thả riêng <kbd>Shift</kbd> | Khôi phục phím gốc cho từ đang gõ khi bật Tự động khôi phục từ sai |
| Nhấn và thả riêng <kbd>Ctrl</kbd> | Xóa bộ đệm từ hiện tại |
| <kbd>Shift</kbd>+<kbd>Space</kbd> hoặc <kbd>Shift</kbd>+<kbd>Enter</kbd> | Bỏ qua gõ tắt cho từ hiện tại |

## Tệp lưu trữ

NeoUnikey lưu các tệp cấu hình và dữ liệu trong cùng thư mục với `neounikey.exe`.

| Tệp | Mục đích |
| --- | --- |
| `config.ini` | Tùy chọn người dùng trong mục `[NeoUnikey]` |
| `ukmacro.txt` | Bảng gõ tắt mã hóa UTF-8 |
| `keymap.txt` | Ánh xạ phím cho kiểu gõ Tự định nghĩa |
| `uk_process_state.txt` | Trạng thái từng ứng dụng khi bật Bật/Tắt theo từng ứng dụng |

## <a id="bien-dich-tu-ma-nguon"></a>Biên dịch từ mã nguồn

Quá trình biên dịch cần Rust edition 2024 với đích `x86_64-pc-windows-msvc`.

```powershell
cargo test
cargo build --release
```

Cargo xuất tệp thực thi tại `target\release\neounikey.exe`. NeoUnikey liên kết tĩnh thư viện C runtime của MSVC nên tệp thực thi không cần các tệp DLL Visual C++ runtime bên ngoài.

## Giấy phép và ghi nhận

NeoUnikey là dự án độc lập của Josh Matthew và không liên kết với UniKey. Dự án phát hành theo [giấy phép ISC](https://github.com/joshrye/neounikey/blob/main/LICENSE).

Bảng mã, quy tắc bỏ dấu và bố cục hộp thoại lấy từ UniKeyNT 4.6 RC2 của Phạm Kim Long.
