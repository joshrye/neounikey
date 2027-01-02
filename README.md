<div class="hero">
<img src="NeoUnikey.png" alt="Biểu tượng NeoUnikey" width="88" height="88">
<div>
<h1>NeoUnikey</h1>
<p>NeoUnikey là bộ gõ tiếng Việt cho Windows 10 và Windows 11 bản 64-bit.</p>
</div>
</div>

Đọc [hướng dẫn sử dụng](https://joshrye.github.io/neounikey/manual/), xem [phím nóng](#phim-nong), hoặc [biên dịch từ mã nguồn](#bien-dich-tu-ma-nguon).

---

## Tính năng

* **Chạy ngay không cần cài đặt:** Chỉ cần tải và mở một file duy nhất (`neounikey.exe`) là dùng được luôn.
* **Giao diện sắc nét:** Hiển thị rõ ràng trên màn hình độ phân giải cao và tự động đổi màu sáng/tối theo giao diện Windows.
* **Đầy đủ kiểu gõ và bảng mã:** Hỗ trợ các kiểu gõ phổ biến (Telex, VNI...) lẫn kiểu gõ tự chỉnh. Mặc định dùng bảng mã Unicode và không làm mất nội dung bạn đang sao chép (copy) khi gõ.
* **Gõ tắt tiện lợi:** Cho phép lưu rất nhiều từ gõ tắt và tự động viết hoa theo cách bạn nhập.
* **Tự kiểm tra chính tả:** Tự động phát hiện và trả lại phím gốc nếu bạn gõ từ không hợp lệ trong tiếng Việt (rất tiện khi gõ xen kẽ tiếng Anh).
* **Nhớ ngôn ngữ theo từng ứng dụng:** Tự động ghi nhớ bạn đang dùng tiếng Việt hay tiếng Anh cho từng phần mềm riêng biệt.
* **Chuyển đổi bảng mã giữ nguyên định dạng:** Dễ dàng chuyển đổi bảng mã cho đoạn văn bản đang copy hoặc các file `.txt`, `.rtf` mà vẫn giữ nguyên màu sắc và kiểu trình bày.
* **Gõ được trong mọi ứng dụng hệ thống:** Mặc định chạy bằng quyền quản trị (Admin) để gõ được tiếng Việt trong các cửa sổ như Task Manager hay Terminal (có thể tắt trong bảng điều khiển nếu không cần).

## Ảnh chụp màn hình

### Bảng điều khiển

| Chế độ sáng | Chế độ tối |
| --- | --- |
| ![Bảng điều khiển NeoUnikey ở chế độ sáng](screenshots/control-panel-light.png) | ![Bảng điều khiển NeoUnikey ở chế độ tối](screenshots/control-panel-dark.png) |

### Công cụ chuyển mã

| Chế độ sáng | Chế độ tối |
| --- | --- |
| ![Công cụ chuyển mã ở chế độ sáng](screenshots/toolkit-light.png) | ![Công cụ chuyển mã ở chế độ tối](screenshots/toolkit-dark.png) |

### Bảng gõ tắt

| Chế độ sáng | Chế độ tối |
| --- | --- |
| ![Bảng gõ tắt ở chế độ sáng](screenshots/macro-light.png) | ![Bảng gõ tắt ở chế độ tối](screenshots/macro-dark.png) |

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
