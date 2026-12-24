/*
 * ak-win: 轻量级 Windows 原生窗口枚举、抓帧与 GDI+ 图像编码工具
 *        （替代 88 MB @maaxyz/maa-node 与 19.6 MB 运行时 sharp）。
 *
 * 仅依赖 Windows 系统库（user32 / gdi32 / dwmapi / ole32 + 动态加载 gdiplus.dll），
 * 零第三方 DLL，静态编译约 30-45 KB。
 *
 * 用法：
 *   1) ak-win --list
 *      枚举当前可见顶层窗口，输出 UTF-8 JSON 数组：
 *      [{"hwnd":"123456","title":"明日方舟","className":"UnityWndClass"}, ...]
 *
 *   2) ak-win --capture <hwnd> [--method WGC|PrintWindow|PrintWindowFull|WGCCompat|ScreenDC|GDI] [--fps <N>] [--size <maxW> <maxH>]
 *      常驻二进制抓帧进程（避免 30fps 下反复创建进程开销）：
 *        stdin  每次接收 1 字节命令：
 *          'G'         使用当前方式抓 1 帧，输出 24-bit BMP
 *          'P'         使用当前方式抓 1 帧，经 GDI+ 编码为 PNG 输出
 *          'S'         挂起并释放当前 WGC 采集会话（空闲等待期间 0 DWM/GPU 占用，下次 'G'/'P' 自动恢复）
 *          '0'..'5'    切换方式（0=PrintWindow, 1=PrintWindowFull, 2=ScreenDC, 3=GDI, 4=WGC无边框, 5=WGC兼容）并抓 1 帧 BMP
 *          'Q' / EOF   优雅释放 GDI/GDI+/D3D11/WGC 资源并退出
 *        stdout 每次回复 16 字节帧头 + 负载：
 *          [0..3]   "AKFM"
 *          [4..7]   uint32 LE width  (0 表示失败)
 *          [8..11]  uint32 LE height (0 表示失败)
 *          [12..15] uint32 LE byteLen（成功时为 BMP/PNG 字节数；失败时为 UTF-8 错误信息字节数）
 *          [16..]   负载字节
 *
 *   3) ak-win --encode-png
 *      从 stdin 读取完整图片（BMP/PNG/JPEG），经 GDI+ 编码为 PNG 写到 stdout。
 *
 *   4) ak-win --encode-jpeg <width> <height> <quality>
 *      从 stdin 读取完整图片（BMP/PNG/JPEG），经 GDI+ 高质量双线性缩放到 <width>x<height>
 *      （0 表示保持原尺寸）并以 <quality>(1-100) 编码 JPEG 写到 stdout。
 *
 *   5) ak-win --encode-stream
 *      常驻二进制编码管线（供无 ffmpeg 时的 MjpegSink 高速编码，免每帧拉起子进程）：
 *        stdin  循环读取 20 字节请求头 + payload：
 *          [0..3]   "AKEN"
 *          [4]      format ('P' = PNG, 'J' = JPEG)
 *          [5]      quality (1..100, JPEG 有效)
 *          [6..7]   reserved (0)
 *          [8..11]  uint32 LE targetWidth  (0=保持源宽)
 *          [12..15] uint32 LE targetHeight (0=保持源高)
 *          [16..19] uint32 LE inputByteLen (0=优雅退出)
 *          [20..]   输入图片字节（BMP/PNG/JPEG）
 *        stdout 每次回复标准 16 字节 "AKFM" 帧头 + 编码后字节（或 width=0 错误信息）。
 *
 *   6) ak-win --watch <hwnd> [--sidebar <sidebarHwnd>]
 *      原生常驻窗口位置与光标采样器（替代 watch-window.ps1，零 PowerShell、零 GetAsyncKeyState）：
 *      每 25ms 采样一次，在位置/焦点/光标变化或每 150ms 保底向 stdout 输出单行 UTF-8 JSON（物理像素），
 *      目标窗口销毁时输出 {"exists":false} 并退出。
 *
 *   7) ak-win --version
 */

#define _CRT_SECURE_NO_WARNINGS
#define WIN32_LEAN_AND_MEAN
#define COBJMACROS

#include <windows.h>
#include <dwmapi.h>
#include <d3d11.h>
#include <dxgi.h>
#include <objbase.h>
#include <fcntl.h>
#include <io.h>
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef PW_CLIENTONLY
#define PW_CLIENTONLY 0x00000001
#endif
#ifndef PW_RENDERFULLCONTENT
#define PW_RENDERFULLCONTENT 0x00000002
#endif
#ifndef DWMWA_EXTENDED_FRAME_BOUNDS
#define DWMWA_EXTENDED_FRAME_BOUNDS 9
#endif
#ifndef DWMWA_CLOAKED
#define DWMWA_CLOAKED 14
#endif
#ifndef PROCESS_QUERY_LIMITED_INFORMATION
#define PROCESS_QUERY_LIMITED_INFORMATION 0x1000
#endif

#define AK_WIN_VERSION "0.5.0"

/* 动态开启 Per-Monitor V2 DPI 感知，确保 125%/150%/200% 缩放下仍抓到真实原生分辨率 */
static void enable_dpi_awareness(void) {
    HMODULE u32 = GetModuleHandleA("user32.dll");
    if (u32) {
        typedef BOOL(WINAPI *SetDpiCtxFn)(HANDLE);
        SetDpiCtxFn fn = (SetDpiCtxFn)(void *)GetProcAddress(u32, "SetProcessDpiAwarenessContext");
        if (fn && fn((HANDLE)(intptr_t)-4)) { /* DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 */
            return;
        }
    }
    SetProcessDPIAware();
}

/* ---------- GDI+ Flat API 动态加载（零外部 DLL 依赖） ---------- */
#define GP_PIXELFORMAT_24BPP_RGB 0x00021808
#define GP_INTERPOLATION_HQ_BILINEAR 6
#define GP_PIXEL_OFFSET_HALF 4
#define GP_ENCODER_PARAM_TYPE_LONG 4

typedef struct {
    UINT32 GdiplusVersion;
    void *DebugEventCallback;
    BOOL SuppressBackgroundThread;
    BOOL SuppressExternalCodecs;
} GpStartupInput;

typedef struct {
    GUID Guid;
    ULONG NumberOfValues;
    ULONG Type;
    void *Value;
} GpEncoderParameter;

typedef struct {
    UINT Count;
    GpEncoderParameter Parameter[1];
} GpEncoderParameters;

typedef int (WINAPI *FnGdiplusStartup)(ULONG_PTR *, const GpStartupInput *, void *);
typedef void (WINAPI *FnGdiplusShutdown)(ULONG_PTR);
typedef int (WINAPI *FnGdipCreateBitmapFromHBITMAP)(HBITMAP, HPALETTE, void **);
typedef int (WINAPI *FnGdipCreateBitmapFromStream)(IStream *, void **);
typedef int (WINAPI *FnGdipCreateBitmapFromScan0)(INT, INT, INT, INT, BYTE *, void **);
typedef int (WINAPI *FnGdipGetImageWidth)(void *, UINT *);
typedef int (WINAPI *FnGdipGetImageHeight)(void *, UINT *);
typedef int (WINAPI *FnGdipGetImageGraphicsContext)(void *, void **);
typedef int (WINAPI *FnGdipSetInterpolationMode)(void *, INT);
typedef int (WINAPI *FnGdipSetPixelOffsetMode)(void *, INT);
typedef int (WINAPI *FnGdipDrawImageRectI)(void *, void *, INT, INT, INT, INT);
typedef int (WINAPI *FnGdipDeleteGraphics)(void *);
typedef int (WINAPI *FnGdipSaveImageToStream)(void *, IStream *, const CLSID *, const void *);
typedef int (WINAPI *FnGdipDisposeImage)(void *);

typedef struct {
    int ready;
    HMODULE dll;
    ULONG_PTR token;
    FnGdiplusStartup Startup;
    FnGdiplusShutdown Shutdown;
    FnGdipCreateBitmapFromHBITMAP CreateBitmapFromHBITMAP;
    FnGdipCreateBitmapFromStream CreateBitmapFromStream;
    FnGdipCreateBitmapFromScan0 CreateBitmapFromScan0;
    FnGdipGetImageWidth GetImageWidth;
    FnGdipGetImageHeight GetImageHeight;
    FnGdipGetImageGraphicsContext GetImageGraphicsContext;
    FnGdipSetInterpolationMode SetInterpolationMode;
    FnGdipSetPixelOffsetMode SetPixelOffsetMode;
    FnGdipDrawImageRectI DrawImageRectI;
    FnGdipDeleteGraphics DeleteGraphics;
    FnGdipSaveImageToStream SaveImageToStream;
    FnGdipDisposeImage DisposeImage;
} GdipCtx;

static GdipCtx g_gdip = { 0 };

/* Windows 内置 GDI+ 编码器 CLSID（XP~Win11 恒定不变） */
static const CLSID CLSID_PNG_ENCODER = {
    0x557cf406, 0x1a04, 0x11d3, { 0x9a, 0x73, 0x00, 0x00, 0xf8, 0x1e, 0xf3, 0x2e }
};
static const CLSID CLSID_JPEG_ENCODER = {
    0x557cf401, 0x1a04, 0x11d3, { 0x9a, 0x73, 0x00, 0x00, 0xf8, 0x1e, 0xf3, 0x2e }
};
static const GUID GUID_ENCODER_QUALITY = {
    0x1d5be4b5, 0xfa4a, 0x452d, { 0x9c, 0xdd, 0x5d, 0xb3, 0x51, 0x05, 0xe7, 0xeb }
};

static int gdip_init(const char **err_out) {
    if (g_gdip.ready) return 1;
    g_gdip.dll = LoadLibraryA("gdiplus.dll");
    if (!g_gdip.dll) {
        if (err_out) *err_out = "LoadLibrary(gdiplus.dll) failed";
        return 0;
    }

#define LOAD_GP(field, sym) \
    do { \
        g_gdip.field = (Fn##sym)(void *)GetProcAddress(g_gdip.dll, #sym); \
        if (!g_gdip.field) { \
            FreeLibrary(g_gdip.dll); \
            memset(&g_gdip, 0, sizeof(g_gdip)); \
            if (err_out) *err_out = "missing gdiplus symbol: " #sym; \
            return 0; \
        } \
    } while (0)

    LOAD_GP(Startup, GdiplusStartup);
    LOAD_GP(Shutdown, GdiplusShutdown);
    LOAD_GP(CreateBitmapFromHBITMAP, GdipCreateBitmapFromHBITMAP);
    LOAD_GP(CreateBitmapFromStream, GdipCreateBitmapFromStream);
    LOAD_GP(CreateBitmapFromScan0, GdipCreateBitmapFromScan0);
    LOAD_GP(GetImageWidth, GdipGetImageWidth);
    LOAD_GP(GetImageHeight, GdipGetImageHeight);
    LOAD_GP(GetImageGraphicsContext, GdipGetImageGraphicsContext);
    LOAD_GP(SetInterpolationMode, GdipSetInterpolationMode);
    LOAD_GP(SetPixelOffsetMode, GdipSetPixelOffsetMode);
    LOAD_GP(DrawImageRectI, GdipDrawImageRectI);
    LOAD_GP(DeleteGraphics, GdipDeleteGraphics);
    LOAD_GP(SaveImageToStream, GdipSaveImageToStream);
    LOAD_GP(DisposeImage, GdipDisposeImage);
#undef LOAD_GP

    GpStartupInput input;
    memset(&input, 0, sizeof(input));
    input.GdiplusVersion = 1;
    if (g_gdip.Startup(&g_gdip.token, &input, NULL) != 0) {
        FreeLibrary(g_gdip.dll);
        memset(&g_gdip, 0, sizeof(g_gdip));
        if (err_out) *err_out = "GdiplusStartup failed";
        return 0;
    }
    g_gdip.ready = 1;
    return 1;
}

static void gdip_shutdown(void) {
    if (!g_gdip.ready) return;
    if (g_gdip.Shutdown && g_gdip.token) {
        g_gdip.Shutdown(g_gdip.token);
    }
    if (g_gdip.dll) {
        FreeLibrary(g_gdip.dll);
    }
    memset(&g_gdip, 0, sizeof(g_gdip));
}

/* 将 GDI+ Image 对象编码到新分配的堆缓冲区（调用方负责 free(*out_buf)） */
static int gdip_save_image(void *img, char fmt, int quality, uint8_t **out_buf, uint32_t *out_len, const char **err_out) {
    *out_buf = NULL;
    *out_len = 0;

    IStream *stream = NULL;
    if (FAILED(CreateStreamOnHGlobal(NULL, TRUE, &stream)) || !stream) {
        if (err_out) *err_out = "CreateStreamOnHGlobal failed";
        return 0;
    }

    int status;
    if (fmt == 'J' || fmt == 'j') {
        ULONG q = (ULONG)(quality < 1 ? 1 : (quality > 100 ? 100 : quality));
        GpEncoderParameters params;
        params.Count = 1;
        params.Parameter[0].Guid = GUID_ENCODER_QUALITY;
        params.Parameter[0].NumberOfValues = 1;
        params.Parameter[0].Type = GP_ENCODER_PARAM_TYPE_LONG;
        params.Parameter[0].Value = &q;
        status = g_gdip.SaveImageToStream(img, stream, &CLSID_JPEG_ENCODER, &params);
    } else {
        status = g_gdip.SaveImageToStream(img, stream, &CLSID_PNG_ENCODER, NULL);
    }

    if (status != 0) {
        IStream_Release(stream);
        if (err_out) *err_out = "GdipSaveImageToStream failed";
        return 0;
    }

    LARGE_INTEGER zero;
    zero.QuadPart = 0;
    ULARGE_INTEGER end_pos;
    end_pos.QuadPart = 0;
    if (FAILED(IStream_Seek(stream, zero, STREAM_SEEK_END, &end_pos)) || end_pos.QuadPart == 0 || end_pos.QuadPart > 0x7FFFFFFFu) {
        IStream_Release(stream);
        if (err_out) *err_out = "empty encoded stream";
        return 0;
    }

    HGLOBAL hmem = NULL;
    if (FAILED(GetHGlobalFromStream(stream, &hmem)) || !hmem) {
        IStream_Release(stream);
        if (err_out) *err_out = "GetHGlobalFromStream failed";
        return 0;
    }

    void *locked = GlobalLock(hmem);
    if (!locked) {
        IStream_Release(stream);
        if (err_out) *err_out = "GlobalLock failed";
        return 0;
    }

    uint32_t len = (uint32_t)end_pos.QuadPart;
    uint8_t *copy = (uint8_t *)malloc(len);
    if (!copy) {
        GlobalUnlock(hmem);
        IStream_Release(stream);
        if (err_out) *err_out = "out of memory";
        return 0;
    }
    memcpy(copy, locked, len);
    GlobalUnlock(hmem);
    IStream_Release(stream);

    *out_buf = copy;
    *out_len = len;
    return 1;
}

/* 对内存中的任意图片（BMP/PNG/JPEG）执行可选缩放并编码为 PNG 或 JPEG */
static int gdip_encode_memory(
    const uint8_t *in_buf,
    uint32_t in_len,
    char fmt,
    uint32_t target_w,
    uint32_t target_h,
    int quality,
    uint32_t *out_w,
    uint32_t *out_h,
    uint8_t **out_buf,
    uint32_t *out_len,
    const char **err_out
) {
    *out_buf = NULL;
    *out_len = 0;
    if (out_w) *out_w = 0;
    if (out_h) *out_h = 0;

    if (!in_buf || in_len < 16) {
        if (err_out) *err_out = "input buffer too small";
        return 0;
    }
    if (!gdip_init(err_out)) return 0;

    HGLOBAL h_in = GlobalAlloc(GMEM_MOVEABLE, in_len);
    if (!h_in) {
        if (err_out) *err_out = "GlobalAlloc failed";
        return 0;
    }
    void *dst = GlobalLock(h_in);
    if (!dst) {
        GlobalFree(h_in);
        if (err_out) *err_out = "GlobalLock input failed";
        return 0;
    }
    memcpy(dst, in_buf, in_len);
    GlobalUnlock(h_in);

    IStream *in_stream = NULL;
    if (FAILED(CreateStreamOnHGlobal(h_in, TRUE, &in_stream)) || !in_stream) {
        GlobalFree(h_in);
        if (err_out) *err_out = "CreateStreamOnHGlobal input failed";
        return 0;
    }

    void *src_img = NULL;
    if (g_gdip.CreateBitmapFromStream(in_stream, &src_img) != 0 || !src_img) {
        IStream_Release(in_stream);
        if (err_out) *err_out = "GdipCreateBitmapFromStream failed";
        return 0;
    }

    UINT sw = 0, sh = 0;
    g_gdip.GetImageWidth(src_img, &sw);
    g_gdip.GetImageHeight(src_img, &sh);
    if (sw == 0 || sh == 0) {
        g_gdip.DisposeImage(src_img);
        IStream_Release(in_stream);
        if (err_out) *err_out = "invalid image dimensions";
        return 0;
    }

    uint32_t dw = target_w > 0 ? target_w : (uint32_t)sw;
    uint32_t dh = target_h > 0 ? target_h : (uint32_t)sh;
    void *target_img = src_img;
    void *scaled_img = NULL;

    if (dw != (uint32_t)sw || dh != (uint32_t)sh) {
        if (g_gdip.CreateBitmapFromScan0((INT)dw, (INT)dh, 0, GP_PIXELFORMAT_24BPP_RGB, NULL, &scaled_img) != 0 || !scaled_img) {
            g_gdip.DisposeImage(src_img);
            IStream_Release(in_stream);
            if (err_out) *err_out = "GdipCreateBitmapFromScan0 failed";
            return 0;
        }
        void *gfx = NULL;
        if (g_gdip.GetImageGraphicsContext(scaled_img, &gfx) != 0 || !gfx) {
            g_gdip.DisposeImage(scaled_img);
            g_gdip.DisposeImage(src_img);
            IStream_Release(in_stream);
            if (err_out) *err_out = "GdipGetImageGraphicsContext failed";
            return 0;
        }
        g_gdip.SetInterpolationMode(gfx, GP_INTERPOLATION_HQ_BILINEAR);
        g_gdip.SetPixelOffsetMode(gfx, GP_PIXEL_OFFSET_HALF);
        int draw_st = g_gdip.DrawImageRectI(gfx, src_img, 0, 0, (INT)dw, (INT)dh);
        g_gdip.DeleteGraphics(gfx);
        if (draw_st != 0) {
            g_gdip.DisposeImage(scaled_img);
            g_gdip.DisposeImage(src_img);
            IStream_Release(in_stream);
            if (err_out) *err_out = "GdipDrawImageRectI failed";
            return 0;
        }
        target_img = scaled_img;
    }

    int ok = gdip_save_image(target_img, fmt, quality, out_buf, out_len, err_out);
    if (scaled_img) g_gdip.DisposeImage(scaled_img);
    g_gdip.DisposeImage(src_img);
    IStream_Release(in_stream);

    if (ok) {
        if (out_w) *out_w = dw;
        if (out_h) *out_h = dh;
    }
    return ok;
}

/* ---------- JSON 字符串转义输出（UTF-8） ---------- */
static void print_json_escaped(const char *s) {
    putchar('"');
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        unsigned char c = *p;
        switch (c) {
            case '"':  fputs("\\\"", stdout); break;
            case '\\': fputs("\\\\", stdout); break;
            case '\b': fputs("\\b", stdout);  break;
            case '\f': fputs("\\f", stdout);  break;
            case '\n': fputs("\\n", stdout);  break;
            case '\r': fputs("\\r", stdout);  break;
            case '\t': fputs("\\t", stdout);  break;
            default:
                if (c < 0x20) {
                    printf("\\u%04x", (unsigned int)c);
                } else {
                    putchar((int)c);
                }
                break;
        }
    }
    putchar('"');
}

static int wide_to_utf8(const wchar_t *w, char *out, int out_cap) {
    if (!w || !w[0]) {
        if (out_cap > 0) out[0] = '\0';
        return 0;
    }
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, out, out_cap, NULL, NULL);
    if (n <= 0) {
        if (out_cap > 0) out[0] = '\0';
        return 0;
    }
    return n - 1;
}

/* ---------- 模式 1：枚举窗口 ---------- */
static void get_window_process_basename(HWND hwnd, char *out_utf8, int out_cap) {
    if (!out_utf8 || out_cap <= 0) return;
    out_utf8[0] = '\0';
    DWORD pid = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid == 0) return;

    HANDLE hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
    if (!hproc) return;

    typedef BOOL(WINAPI *QueryFullNameFn)(HANDLE, DWORD, LPWSTR, PDWORD);
    static QueryFullNameFn pQueryFullName = NULL;
    static int queried_fn = 0;
    if (!queried_fn) {
        HMODULE k32 = GetModuleHandleA("kernel32.dll");
        if (k32) {
            pQueryFullName = (QueryFullNameFn)(void *)GetProcAddress(k32, "QueryFullProcessImageNameW");
        }
        queried_fn = 1;
    }

    if (pQueryFullName) {
        wchar_t pathW[1024];
        DWORD len = (DWORD)(sizeof(pathW) / sizeof(pathW[0]));
        if (pQueryFullName(hproc, 0, pathW, &len) && len > 0) {
            pathW[sizeof(pathW) / sizeof(pathW[0]) - 1] = L'\0';
            const wchar_t *base = pathW;
            for (const wchar_t *p = pathW; *p; p++) {
                if (*p == L'\\' || *p == L'/') base = p + 1;
            }
            if (base[0]) {
                wide_to_utf8(base, out_utf8, out_cap);
            }
        }
    }
    CloseHandle(hproc);
}

typedef struct {
    int found;
    int64_t best_area;
    RECT best_rect;
    wchar_t best_class[64];
} EmuDisplayFindCtx;

static BOOL CALLBACK find_emu_display_cb(HWND child, LPARAM lparam) {
    EmuDisplayFindCtx *ctx = (EmuDisplayFindCtx *)lparam;
    if (!IsWindowVisible(child)) return TRUE;

    wchar_t cls[128];
    int clen = GetClassNameW(child, cls, (int)(sizeof(cls) / sizeof(cls[0])));
    if (clen <= 0) cls[0] = L'\0';
    else cls[sizeof(cls) / sizeof(cls[0]) - 1] = L'\0';

    int matched = (_wcsicmp(cls, L"nemuwin") == 0);
    if (!matched) {
        wchar_t title[128];
        int tlen = GetWindowTextW(child, title, (int)(sizeof(title) / sizeof(title[0])));
        if (tlen > 0) {
            title[sizeof(title) / sizeof(title[0]) - 1] = L'\0';
            if (_wcsicmp(title, L"nemudisplay") == 0) matched = 1;
        }
    }
    if (!matched) return TRUE;

    RECT r;
    if (!GetWindowRect(child, &r)) return TRUE;
    int w = (int)(r.right - r.left);
    int h = (int)(r.bottom - r.top);
    if (w < 160 || h < 90) return TRUE;

    int64_t area = (int64_t)w * (int64_t)h;
    if (!ctx->found || area > ctx->best_area) {
        ctx->found = 1;
        ctx->best_area = area;
        ctx->best_rect = r;
        wcsncpy(ctx->best_class, cls[0] ? cls : L"nemuwin", (sizeof(ctx->best_class) / sizeof(ctx->best_class[0])) - 1);
        ctx->best_class[(sizeof(ctx->best_class) / sizeof(ctx->best_class[0])) - 1] = L'\0';
    }
    return TRUE;
}

/* 查找 MuMu 等模拟器的内嵌安卓显示子窗（如 nemuwin / nemudisplay），避开顶栏/工具栏。 */
static int find_emulator_display_child(HWND parent, RECT *out_rect, wchar_t *out_class, int out_class_cap) {
    if (!parent || !IsWindow(parent) || IsIconic(parent)) return 0;
    /* PC UnityWndClass 等无子窗目标直接 O(1) 返回，零 EnumChildWindows 开销 */
    if (!GetWindow(parent, GW_CHILD)) return 0;
    EmuDisplayFindCtx ctx;
    memset(&ctx, 0, sizeof(ctx));
    EnumChildWindows(parent, find_emu_display_cb, (LPARAM)&ctx);
    if (!ctx.found) return 0;
    if (out_rect) *out_rect = ctx.best_rect;
    if (out_class && out_class_cap > 0) {
        wcsncpy(out_class, ctx.best_class, (size_t)out_class_cap - 1);
        out_class[out_class_cap - 1] = L'\0';
    }
    return 1;
}

typedef struct {
    int found;
    int64_t best_area;
    wchar_t best_class[64];
} DiagChildFindCtx;

static BOOL CALLBACK find_diag_child_cb(HWND child, LPARAM lparam) {
    DiagChildFindCtx *ctx = (DiagChildFindCtx *)lparam;
    if (!IsWindowVisible(child)) return TRUE;
    RECT r;
    if (!GetWindowRect(child, &r)) return TRUE;
    int w = (int)(r.right - r.left);
    int h = (int)(r.bottom - r.top);
    if (w < 320 || h < 180) return TRUE;
    wchar_t cls[128];
    int clen = GetClassNameW(child, cls, (int)(sizeof(cls) / sizeof(cls[0])));
    if (clen <= 0) return TRUE;
    cls[sizeof(cls) / sizeof(cls[0]) - 1] = L'\0';
    if (_wcsicmp(cls, L"Chrome_RenderWidgetHostHWND") == 0 ||
        _wcsicmp(cls, L"Intermediate D3D Window") == 0 ||
        _wcsicmp(cls, L"SHELLDLL_DefView") == 0 ||
        _wcsicmp(cls, L"SysListView32") == 0) {
        return TRUE;
    }
    int64_t area = (int64_t)w * (int64_t)h;
    if (!ctx->found || area > ctx->best_area) {
        ctx->found = 1;
        ctx->best_area = area;
        wcsncpy(ctx->best_class, cls, (sizeof(ctx->best_class) / sizeof(ctx->best_class[0])) - 1);
        ctx->best_class[(sizeof(ctx->best_class) / sizeof(ctx->best_class[0])) - 1] = L'\0';
    }
    return TRUE;
}

/* 仅用于排障诊断：记录未识别模拟器的最大可见内嵌渲染子窗类名（如雷电 TheRender / 蓝叠等），不影响选窗或几何。 */
static int find_largest_diag_child_class(HWND parent, wchar_t *out_class, int out_class_cap) {
    if (!parent || !out_class || out_class_cap <= 0 || IsIconic(parent)) return 0;
    if (!GetWindow(parent, GW_CHILD)) return 0;
    DiagChildFindCtx ctx;
    memset(&ctx, 0, sizeof(ctx));
    EnumChildWindows(parent, find_diag_child_cb, (LPARAM)&ctx);
    if (!ctx.found) return 0;
    wcsncpy(out_class, ctx.best_class, (size_t)out_class_cap - 1);
    out_class[out_class_cap - 1] = L'\0';
    return 1;
}

/* 解析窗口真实画面客户区（物理屏幕坐标）：
 * - 若为 MuMu 模拟器主窗（含可见 nemuwin 显示子窗），返回去掉顶栏/侧边工具栏后的纯安卓画面区域；
 * - 否则返回标准 GetClientRect + ClientToScreen。 */
static int resolve_content_rect_screen(HWND hwnd, RECT *out_screen_rect, wchar_t *out_source_cls, int out_source_cap) {
    if (out_source_cls && out_source_cap > 0) out_source_cls[0] = L'\0';
    if (!hwnd || !out_screen_rect) return 0;
    RECT cr;
    if (!GetClientRect(hwnd, &cr)) return 0;
    int cw = (int)(cr.right - cr.left);
    int ch = (int)(cr.bottom - cr.top);
    if (cw <= 0 || ch <= 0) return 0;
    POINT origin = { cr.left, cr.top };
    if (!ClientToScreen(hwnd, &origin)) return 0;

    RECT base_rect;
    base_rect.left = origin.x;
    base_rect.top = origin.y;
    base_rect.right = origin.x + cw;
    base_rect.bottom = origin.y + ch;

    RECT emu_rect;
    wchar_t emu_cls[64];
    emu_cls[0] = L'\0';
    if (find_emulator_display_child(hwnd, &emu_rect, emu_cls, (int)(sizeof(emu_cls) / sizeof(emu_cls[0])))) {
        const LONG tol = 8;
        if (emu_rect.left >= base_rect.left - tol &&
            emu_rect.top >= base_rect.top - tol &&
            emu_rect.right <= base_rect.right + tol &&
            emu_rect.bottom <= base_rect.bottom + tol) {
            if (emu_rect.left < base_rect.left) emu_rect.left = base_rect.left;
            if (emu_rect.top < base_rect.top) emu_rect.top = base_rect.top;
            if (emu_rect.right > base_rect.right) emu_rect.right = base_rect.right;
            if (emu_rect.bottom > base_rect.bottom) emu_rect.bottom = base_rect.bottom;
            if ((emu_rect.right - emu_rect.left) >= 160 && (emu_rect.bottom - emu_rect.top) >= 90) {
                *out_screen_rect = emu_rect;
                if (out_source_cls && out_source_cap > 0) {
                    wcsncpy(out_source_cls, emu_cls[0] ? emu_cls : L"nemuwin", (size_t)out_source_cap - 1);
                    out_source_cls[out_source_cap - 1] = L'\0';
                }
                return 1;
            }
        }
    }

    *out_screen_rect = base_rect;
    return 1;
}

typedef struct {
    int count;
} EnumCtx;

static BOOL CALLBACK enum_windows_cb(HWND hwnd, LPARAM lparam) {
    EnumCtx *ctx = (EnumCtx *)lparam;
    if (!IsWindowVisible(hwnd)) return TRUE;

    /* 过滤被 Windows 挂起隐藏的 UWP 幽灵窗口（例如后台计算器/设置） */
    DWORD cloaked = 0;
    if (SUCCEEDED(DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &cloaked, sizeof(cloaked))) && cloaked != 0) {
        return TRUE;
    }

    /* 过滤点击穿透或隶属主窗的悬浮工具层（如 MuMu 键位提示窗 Qt5156QWindowToolSaveBits），避免误选 */
    LONG_PTR ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if ((ex_style & WS_EX_TOOLWINDOW) &&
        ((ex_style & WS_EX_TRANSPARENT) || GetWindow(hwnd, GW_OWNER) != NULL)) {
        return TRUE;
    }

    int len = GetWindowTextLengthW(hwnd);
    if (len <= 0) return TRUE;

    wchar_t titleW[512];
    int got = GetWindowTextW(hwnd, titleW, (int)(sizeof(titleW) / sizeof(titleW[0])));
    if (got <= 0) return TRUE;
    titleW[511] = L'\0';

    /* 跳过纯空白标题 */
    int has_non_ws = 0;
    for (int i = 0; titleW[i]; i++) {
        if (titleW[i] != L' ' && titleW[i] != L'\t' && titleW[i] != L'\r' && titleW[i] != L'\n') {
            has_non_ws = 1;
            break;
        }
    }
    if (!has_non_ws) return TRUE;

    wchar_t classW[256];
    int clen = GetClassNameW(hwnd, classW, (int)(sizeof(classW) / sizeof(classW[0])));
    if (clen <= 0) classW[0] = L'\0';
    else classW[255] = L'\0';

    char titleUtf8[2048];
    char classUtf8[1024];
    char procUtf8[256];
    char dispUtf8[128];
    char childUtf8[128];
    dispUtf8[0] = '\0';
    childUtf8[0] = '\0';
    wide_to_utf8(titleW, titleUtf8, (int)sizeof(titleUtf8));
    wide_to_utf8(classW, classUtf8, (int)sizeof(classUtf8));
    get_window_process_basename(hwnd, procUtf8, (int)sizeof(procUtf8));

    wchar_t dispW[64];
    if (find_emulator_display_child(hwnd, NULL, dispW, (int)(sizeof(dispW) / sizeof(dispW[0])))) {
        wide_to_utf8(dispW, dispUtf8, (int)sizeof(dispUtf8));
    } else if (find_largest_diag_child_class(hwnd, dispW, (int)(sizeof(dispW) / sizeof(dispW[0])))) {
        wide_to_utf8(dispW, childUtf8, (int)sizeof(childUtf8));
    }

    if (ctx->count > 0) putchar(',');
    printf("{\"hwnd\":\"%llu\",\"title\":", (unsigned long long)(uintptr_t)hwnd);
    print_json_escaped(titleUtf8);
    fputs(",\"className\":", stdout);
    print_json_escaped(classUtf8);
    if (procUtf8[0]) {
        fputs(",\"processName\":", stdout);
        print_json_escaped(procUtf8);
    }
    if (dispUtf8[0]) {
        fputs(",\"displayClass\":", stdout);
        print_json_escaped(dispUtf8);
    }
    if (childUtf8[0]) {
        fputs(",\"childClass\":", stdout);
        print_json_escaped(childUtf8);
    }
    putchar('}');
    ctx->count++;
    return TRUE;
}

static int cmd_list(void) {
    EnumCtx ctx = { 0 };
    putchar('[');
    EnumWindows(enum_windows_cb, (LPARAM)&ctx);
    puts("]");
    fflush(stdout);
    return 0;
}

/* ---------- 模式 2：常驻抓帧器 ---------- */
enum {
    METHOD_PRINT_WINDOW = 0,       /* PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT) */
    METHOD_PRINT_WINDOW_FULL = 1,  /* PrintWindow(PW_RENDERFULLCONTENT) 再裁客户区 */
    METHOD_SCREEN_DC = 2,          /* GetDC(NULL) + BitBlt(客户区屏幕坐标) */
    METHOD_GDI = 3,                /* GetDC(hwnd) + BitBlt */
    METHOD_WGC = 4,                /* Windows Graphics Capture（无黄框模式，仅在系统支持关闭采集边框时启用） */
    METHOD_WGC_COMPAT = 5          /* Windows Graphics Capture（兼容模式，Win10 等无法隐藏系统边框时作为提权窗口兜底） */
};

/* ---------- Windows Graphics Capture (WGC) 纯 C 动态调用（零额外 DLL / 零 C++/WinRT） ---------- */
typedef void *AK_HSTRING;
typedef struct {
    INT32 Width;
    INT32 Height;
} AK_SizeInt32;

static const GUID AK_IID_IGraphicsCaptureItemInterop =
    { 0x3628E81B, 0x3CAC, 0x4C60, { 0xB7, 0xF4, 0x23, 0xCE, 0x0E, 0x0C, 0x33, 0x56 } };
static const GUID AK_IID_IGraphicsCaptureItem =
    { 0x79C3F95B, 0x31F7, 0x4EC2, { 0xA4, 0x64, 0x63, 0x2E, 0xF5, 0xD3, 0x07, 0x60 } };
static const GUID AK_IID_IDirect3D11CaptureFramePoolStatics2 =
    { 0x589B103F, 0x6BBC, 0x5DF5, { 0xA9, 0x91, 0x02, 0xE2, 0x8B, 0x3B, 0x66, 0xD5 } };
static const GUID AK_IID_IDirect3DDevice =
    { 0xA37624AB, 0x8D5F, 0x4650, { 0x9D, 0x3E, 0x9E, 0xAE, 0x3D, 0x9B, 0xC6, 0x70 } };
static const GUID AK_IID_IGraphicsCaptureSession2 =
    { 0x2C39AE40, 0x7D2E, 0x5044, { 0x80, 0x4E, 0x8B, 0x67, 0x99, 0xD4, 0xCF, 0x9E } };
static const GUID AK_IID_IGraphicsCaptureSession3 =
    { 0xF2CDD966, 0x22AE, 0x5EA1, { 0x95, 0x96, 0x3A, 0x28, 0x93, 0x44, 0xC3, 0xBE } };
static const GUID AK_IID_IGraphicsCaptureSession5 =
    { 0x67C0EA62, 0x1F85, 0x5061, { 0x92, 0x5A, 0x23, 0x9B, 0xE0, 0xAC, 0x09, 0xCB } };
static const GUID AK_IID_IDirect3DDxgiInterfaceAccess =
    { 0xA9B3D012, 0x3DF2, 0x4EE3, { 0xB8, 0xD1, 0x86, 0x95, 0xF4, 0x57, 0xD3, 0xC1 } };
static const GUID AK_IID_IClosable =
    { 0x30D5A829, 0x7FA4, 0x4026, { 0x83, 0xBB, 0xD7, 0x5B, 0xAE, 0x4E, 0xA9, 0x9E } };
static const GUID AK_IID_IDXGIDevice =
    { 0x54EC77FA, 0x1377, 0x44E6, { 0x8C, 0x32, 0x88, 0xFD, 0x5F, 0x44, 0xC8, 0x4C } };
static const GUID AK_IID_ID3D11Texture2D =
    { 0x6F15AAF2, 0xD208, 0x4E89, { 0x9A, 0xB4, 0x48, 0x95, 0x35, 0xD3, 0x4F, 0x9C } };

#define AK_IINSPECTABLE_SLOTS \
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(void *, REFIID, void **); \
    ULONG   (STDMETHODCALLTYPE *AddRef)(void *); \
    ULONG   (STDMETHODCALLTYPE *Release)(void *); \
    HRESULT (STDMETHODCALLTYPE *GetIids)(void *, ULONG *, IID **); \
    HRESULT (STDMETHODCALLTYPE *GetRuntimeClassName)(void *, AK_HSTRING *); \
    HRESULT (STDMETHODCALLTYPE *GetTrustLevel)(void *, int *)

typedef struct {
    struct {
        HRESULT (STDMETHODCALLTYPE *QueryInterface)(void *, REFIID, void **);
        ULONG   (STDMETHODCALLTYPE *AddRef)(void *);
        ULONG   (STDMETHODCALLTYPE *Release)(void *);
        HRESULT (STDMETHODCALLTYPE *CreateForWindow)(void *, HWND, REFIID, void **);
        HRESULT (STDMETHODCALLTYPE *CreateForMonitor)(void *, HMONITOR, REFIID, void **);
    } *lpVtbl;
} WgcItemInterop;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *get_DisplayName)(void *, AK_HSTRING *);
        HRESULT (STDMETHODCALLTYPE *get_Size)(void *, AK_SizeInt32 *);
    } *lpVtbl;
} WgcItem;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *CreateFreeThreaded)(void *, void *, int, INT32, AK_SizeInt32, void **);
    } *lpVtbl;
} WgcPoolStatics2;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *Recreate)(void *, void *, int, INT32, AK_SizeInt32);
        HRESULT (STDMETHODCALLTYPE *TryGetNextFrame)(void *, void **);
        HRESULT (STDMETHODCALLTYPE *add_FrameArrived)(void *, void *, int64_t *);
        HRESULT (STDMETHODCALLTYPE *remove_FrameArrived)(void *, int64_t);
        HRESULT (STDMETHODCALLTYPE *CreateCaptureSession)(void *, void *, void **);
    } *lpVtbl;
} WgcPool;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *StartCapture)(void *);
    } *lpVtbl;
} WgcSession;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *get_IsCursorCaptureEnabled)(void *, uint8_t *);
        HRESULT (STDMETHODCALLTYPE *put_IsCursorCaptureEnabled)(void *, uint8_t);
    } *lpVtbl;
} WgcSession2;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *get_IsBorderRequired)(void *, uint8_t *);
        HRESULT (STDMETHODCALLTYPE *put_IsBorderRequired)(void *, uint8_t);
    } *lpVtbl;
} WgcSession3;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *get_MinUpdateInterval)(void *, int64_t *);
        HRESULT (STDMETHODCALLTYPE *put_MinUpdateInterval)(void *, int64_t);
    } *lpVtbl;
} WgcSession5;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *get_Surface)(void *, void **);
        HRESULT (STDMETHODCALLTYPE *get_SystemRelativeTime)(void *, int64_t *);
        HRESULT (STDMETHODCALLTYPE *get_ContentSize)(void *, AK_SizeInt32 *);
    } *lpVtbl;
} WgcFrame;

typedef struct {
    struct {
        HRESULT (STDMETHODCALLTYPE *QueryInterface)(void *, REFIID, void **);
        ULONG   (STDMETHODCALLTYPE *AddRef)(void *);
        ULONG   (STDMETHODCALLTYPE *Release)(void *);
        HRESULT (STDMETHODCALLTYPE *GetInterface)(void *, REFIID, void **);
    } *lpVtbl;
} WgcDxgiAccess;

typedef struct {
    struct {
        AK_IINSPECTABLE_SLOTS;
        HRESULT (STDMETHODCALLTYPE *Close)(void *);
    } *lpVtbl;
} WgcClosable;

typedef HRESULT (WINAPI *FnRoInitialize)(int);
typedef void    (WINAPI *FnRoUninitialize)(void);
typedef HRESULT (WINAPI *FnRoGetActivationFactory)(AK_HSTRING, REFIID, void **);
typedef HRESULT (WINAPI *FnWindowsCreateString)(LPCWSTR, UINT32, AK_HSTRING *);
typedef HRESULT (WINAPI *FnWindowsDeleteString)(AK_HSTRING);
typedef HRESULT (WINAPI *FnD3D11CreateDevice)(
    IDXGIAdapter *, D3D_DRIVER_TYPE, HMODULE, UINT,
    const D3D_FEATURE_LEVEL *, UINT, UINT,
    ID3D11Device **, D3D_FEATURE_LEVEL *, ID3D11DeviceContext **
);
typedef HRESULT (WINAPI *FnCreateDirect3D11DeviceFromDXGIDevice)(IDXGIDevice *, IUnknown **);

typedef struct {
    int ready;
    int borderless_required;
    int has_last_frame;
    int ro_inited;
    int target_fps;
    int max_w;
    int max_h;
    HMODULE combase_dll;
    HMODULE d3d11_dll;
    FnRoUninitialize RoUninitialize;
    ID3D11Device *d3d_dev;
    ID3D11DeviceContext *d3d_ctx;
    IDXGIDevice *dxgi_dev;
    IUnknown *rt_dev_unk;
    void *rt_dev;
    WgcItem *item;
    WgcPool *pool;
    WgcSession *session;
    /* 双缓冲 ping-pong staging 纹理：消除 CopyResource 后立即 Map(READ) 造成的 GPU/DWM 同步卡顿 */
    ID3D11Texture2D *staging[2];
    UINT staging_w[2];
    UINT staging_h[2];
    int staging_valid[2];
    int staging_ox[2];
    int staging_oy[2];
    int staging_cw[2];
    int staging_ch[2];
    int staging_idx;
    INT32 pool_w;
    INT32 pool_h;
} WgcCtx;

static void wgc_close_release(void *ptr) {
    if (!ptr) return;
    IUnknown *u = (IUnknown *)ptr;
    WgcClosable *closable = NULL;
    if (SUCCEEDED(u->lpVtbl->QueryInterface(u, &AK_IID_IClosable, (void **)&closable)) && closable) {
        closable->lpVtbl->Close(closable);
        closable->lpVtbl->Release(closable);
    }
    u->lpVtbl->Release(u);
}

static void wgc_shutdown(WgcCtx *w) {
    if (!w) return;
    for (int i = 0; i < 2; i++) {
        if (w->staging[i]) { w->staging[i]->lpVtbl->Release(w->staging[i]); w->staging[i] = NULL; }
        w->staging_w[i] = 0;
        w->staging_h[i] = 0;
        w->staging_valid[i] = 0;
        w->staging_ox[i] = 0;
        w->staging_oy[i] = 0;
        w->staging_cw[i] = 0;
        w->staging_ch[i] = 0;
    }
    w->staging_idx = 0;
    if (w->session) { wgc_close_release(w->session); w->session = NULL; }
    if (w->pool) { wgc_close_release(w->pool); w->pool = NULL; }
    if (w->item) { ((IUnknown *)w->item)->lpVtbl->Release((IUnknown *)w->item); w->item = NULL; }
    if (w->rt_dev) { ((IUnknown *)w->rt_dev)->lpVtbl->Release((IUnknown *)w->rt_dev); w->rt_dev = NULL; }
    if (w->rt_dev_unk) { w->rt_dev_unk->lpVtbl->Release(w->rt_dev_unk); w->rt_dev_unk = NULL; }
    if (w->dxgi_dev) { w->dxgi_dev->lpVtbl->Release(w->dxgi_dev); w->dxgi_dev = NULL; }
    if (w->d3d_ctx) { w->d3d_ctx->lpVtbl->Release(w->d3d_ctx); w->d3d_ctx = NULL; }
    if (w->d3d_dev) { w->d3d_dev->lpVtbl->Release(w->d3d_dev); w->d3d_dev = NULL; }
    if (w->ro_inited && w->RoUninitialize) {
        w->RoUninitialize();
        w->ro_inited = 0;
    }
    if (w->d3d11_dll) { FreeLibrary(w->d3d11_dll); w->d3d11_dll = NULL; }
    if (w->combase_dll) { FreeLibrary(w->combase_dll); w->combase_dll = NULL; }
    w->RoUninitialize = NULL;
    w->ready = 0;
    w->has_last_frame = 0;
    w->pool_w = 0;
    w->pool_h = 0;
}

static int wgc_init(WgcCtx *w, HWND hwnd, int require_borderless, const char **err_out) {
    if (w->ready && w->borderless_required == require_borderless) return 1;
    wgc_shutdown(w);
    w->borderless_required = require_borderless;

    w->combase_dll = LoadLibraryA("combase.dll");
    w->d3d11_dll = LoadLibraryA("d3d11.dll");
    if (!w->combase_dll || !w->d3d11_dll) {
        if (err_out) *err_out = "WGC requires Windows 10 1903+ (combase/d3d11 missing)";
        wgc_shutdown(w);
        return 0;
    }

    FnRoInitialize pRoInit = (FnRoInitialize)(void *)GetProcAddress(w->combase_dll, "RoInitialize");
    w->RoUninitialize = (FnRoUninitialize)(void *)GetProcAddress(w->combase_dll, "RoUninitialize");
    FnRoGetActivationFactory pRoGetAct = (FnRoGetActivationFactory)(void *)GetProcAddress(w->combase_dll, "RoGetActivationFactory");
    FnWindowsCreateString pCreateStr = (FnWindowsCreateString)(void *)GetProcAddress(w->combase_dll, "WindowsCreateString");
    FnWindowsDeleteString pDelStr = (FnWindowsDeleteString)(void *)GetProcAddress(w->combase_dll, "WindowsDeleteString");
    FnD3D11CreateDevice pCreateD3D = (FnD3D11CreateDevice)(void *)GetProcAddress(w->d3d11_dll, "D3D11CreateDevice");
    FnCreateDirect3D11DeviceFromDXGIDevice pCreateWinRtDev =
        (FnCreateDirect3D11DeviceFromDXGIDevice)(void *)GetProcAddress(w->d3d11_dll, "CreateDirect3D11DeviceFromDXGIDevice");

    if (!pRoInit || !pRoGetAct || !pCreateStr || !pDelStr || !pCreateD3D || !pCreateWinRtDev) {
        if (err_out) *err_out = "WGC WinRT/D3D11 exports unavailable";
        wgc_shutdown(w);
        return 0;
    }

    HRESULT hr = pRoInit(1); /* RO_INIT_MULTITHREADED */
    if (SUCCEEDED(hr)) {
        w->ro_inited = 1;
    } else if (hr != (HRESULT)0x80010106L) { /* RPC_E_CHANGED_MODE 可继续复用当前单元 */
        if (err_out) *err_out = "RoInitialize failed";
        wgc_shutdown(w);
        return 0;
    }

    D3D_FEATURE_LEVEL fl;
    hr = pCreateD3D(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, D3D11_CREATE_DEVICE_BGRA_SUPPORT, NULL, 0, D3D11_SDK_VERSION, &w->d3d_dev, &fl, &w->d3d_ctx);
    if (FAILED(hr) || !w->d3d_dev || !w->d3d_ctx) {
        hr = pCreateD3D(NULL, D3D_DRIVER_TYPE_WARP, NULL, D3D11_CREATE_DEVICE_BGRA_SUPPORT, NULL, 0, D3D11_SDK_VERSION, &w->d3d_dev, &fl, &w->d3d_ctx);
    }
    if (FAILED(hr) || !w->d3d_dev || !w->d3d_ctx) {
        if (err_out) *err_out = "D3D11CreateDevice failed";
        wgc_shutdown(w);
        return 0;
    }

    hr = w->d3d_dev->lpVtbl->QueryInterface(w->d3d_dev, &AK_IID_IDXGIDevice, (void **)&w->dxgi_dev);
    if (FAILED(hr) || !w->dxgi_dev) {
        if (err_out) *err_out = "QueryInterface(IDXGIDevice) failed";
        wgc_shutdown(w);
        return 0;
    }
    /* 将采集用 D3D11 设备降到最低 GPU 调度优先级，避免与前台窗口或 DWM 争抢显卡队列 */
    (void)w->dxgi_dev->lpVtbl->SetGPUThreadPriority(w->dxgi_dev, -7);

    hr = pCreateWinRtDev(w->dxgi_dev, &w->rt_dev_unk);
    if (FAILED(hr) || !w->rt_dev_unk) {
        if (err_out) *err_out = "CreateDirect3D11DeviceFromDXGIDevice failed";
        wgc_shutdown(w);
        return 0;
    }

    hr = w->rt_dev_unk->lpVtbl->QueryInterface(w->rt_dev_unk, &AK_IID_IDirect3DDevice, &w->rt_dev);
    if (FAILED(hr) || !w->rt_dev) {
        if (err_out) *err_out = "QueryInterface(IDirect3DDevice) failed";
        wgc_shutdown(w);
        return 0;
    }

    AK_HSTRING hs = NULL;
    const wchar_t *item_cls = L"Windows.Graphics.Capture.GraphicsCaptureItem";
    if (FAILED(pCreateStr(item_cls, (UINT32)wcslen(item_cls), &hs)) || !hs) {
        if (err_out) *err_out = "WindowsCreateString(GraphicsCaptureItem) failed";
        wgc_shutdown(w);
        return 0;
    }
    WgcItemInterop *interop = NULL;
    hr = pRoGetAct(hs, &AK_IID_IGraphicsCaptureItemInterop, (void **)&interop);
    pDelStr(hs);
    if (FAILED(hr) || !interop) {
        if (err_out) *err_out = "WGC GraphicsCaptureItem unsupported";
        wgc_shutdown(w);
        return 0;
    }

    hr = interop->lpVtbl->CreateForWindow(interop, hwnd, &AK_IID_IGraphicsCaptureItem, (void **)&w->item);
    interop->lpVtbl->Release(interop);
    if (FAILED(hr) || !w->item) {
        if (err_out) *err_out = "WGC CreateForWindow failed";
        wgc_shutdown(w);
        return 0;
    }

    AK_SizeInt32 sz = { 0, 0 };
    if (FAILED(w->item->lpVtbl->get_Size(w->item, &sz)) || sz.Width <= 0 || sz.Height <= 0) {
        if (err_out) *err_out = "WGC empty window size";
        wgc_shutdown(w);
        return 0;
    }

    const wchar_t *pool_cls = L"Windows.Graphics.Capture.Direct3D11CaptureFramePool";
    hs = NULL;
    if (FAILED(pCreateStr(pool_cls, (UINT32)wcslen(pool_cls), &hs)) || !hs) {
        if (err_out) *err_out = "WindowsCreateString(FramePool) failed";
        wgc_shutdown(w);
        return 0;
    }
    WgcPoolStatics2 *pool_statics = NULL;
    hr = pRoGetAct(hs, &AK_IID_IDirect3D11CaptureFramePoolStatics2, (void **)&pool_statics);
    pDelStr(hs);
    if (FAILED(hr) || !pool_statics) {
        if (err_out) *err_out = "WGC CreateFreeThreaded unsupported";
        wgc_shutdown(w);
        return 0;
    }

    /* 使用 3 缓冲降低 DWM 帧池反压，避免前台叠放其他窗口时 DWM 等待可用帧槽 */
    hr = pool_statics->lpVtbl->CreateFreeThreaded(pool_statics, w->rt_dev, 87 /* B8G8R8A8UIntNormalized */, 3, sz, (void **)&w->pool);
    pool_statics->lpVtbl->Release(pool_statics);
    if (FAILED(hr) || !w->pool) {
        if (err_out) *err_out = "WGC CreateFreeThreaded failed";
        wgc_shutdown(w);
        return 0;
    }
    w->pool_w = sz.Width;
    w->pool_h = sz.Height;

    hr = w->pool->lpVtbl->CreateCaptureSession(w->pool, w->item, (void **)&w->session);
    if (FAILED(hr) || !w->session) {
        if (err_out) *err_out = "WGC CreateCaptureSession failed";
        wgc_shutdown(w);
        return 0;
    }

    /* 优先关闭系统黄色采集边框；无边框模式下若系统不支持（如 Win10 旧版），在 StartCapture 前直接放弃以免闪烁黄框 */
    int border_disabled = 0;
    WgcSession3 *sess3 = NULL;
    if (SUCCEEDED(w->session->lpVtbl->QueryInterface(w->session, &AK_IID_IGraphicsCaptureSession3, (void **)&sess3)) && sess3) {
        if (SUCCEEDED(sess3->lpVtbl->put_IsBorderRequired(sess3, 0))) {
            border_disabled = 1;
        }
        sess3->lpVtbl->Release(sess3);
    }
    if (require_borderless && !border_disabled) {
        if (err_out) *err_out = "WGC borderless capture unsupported on this OS";
        wgc_shutdown(w);
        return 0;
    }

    /* 关闭系统光标合成（IsCursorCaptureEnabled=false）：防止 Win11 WGC 强制关闭硬件光标平面(MPO)导致切出其他窗口盖在游戏上时鼠标卡顿；
     * 明日方舟游戏内自带绘制指针（在 D3D 画面里），录像仍保留游戏内指针。 */
    WgcSession2 *sess2 = NULL;
    if (SUCCEEDED(w->session->lpVtbl->QueryInterface(w->session, &AK_IID_IGraphicsCaptureSession2, (void **)&sess2)) && sess2) {
        sess2->lpVtbl->put_IsCursorCaptureEnabled(sess2, 0);
        sess2->lpVtbl->Release(sess2);
    }

    /* Win11 24H2+ 支持通过 IGraphicsCaptureSession5::put_MinUpdateInterval 节流 DWM 采集频率，
     * 避免游戏在后台/被遮挡时 DWM 仍以 60-144Hz 反复合成拷贝 2K/4K 纹理引起系统鼠标掉帧。 */
    WgcSession5 *sess5 = NULL;
    if (SUCCEEDED(w->session->lpVtbl->QueryInterface(w->session, &AK_IID_IGraphicsCaptureSession5, (void **)&sess5)) && sess5) {
        int fps = w->target_fps > 0 ? w->target_fps : 20;
        int interval_ms = 900 / fps;
        if (interval_ms < 16) interval_ms = 16;
        if (interval_ms > 200) interval_ms = 200;
        sess5->lpVtbl->put_MinUpdateInterval(sess5, (int64_t)interval_ms * 10000LL);
        sess5->lpVtbl->Release(sess5);
    }

    hr = w->session->lpVtbl->StartCapture(w->session);
    if (FAILED(hr)) {
        if (err_out) *err_out = "WGC StartCapture failed";
        wgc_shutdown(w);
        return 0;
    }

    w->ready = 1;
    w->has_last_frame = 0;
    return 1;
}

typedef struct {
    HDC mem_dc;
    HBITMAP hbm;
    HGDIOBJ old_obj;
    void *bits;
    int width;
    int height;
    uint32_t stride;
    uint32_t img_bytes;
} DibSurface;

static void dib_free(DibSurface *s) {
    if (s->mem_dc) {
        if (s->old_obj) SelectObject(s->mem_dc, s->old_obj);
        DeleteDC(s->mem_dc);
    }
    if (s->hbm) DeleteObject(s->hbm);
    memset(s, 0, sizeof(*s));
}

static int dib_ensure(DibSurface *s, int w, int h) {
    if (w <= 0 || h <= 0) return 0;
    if (s->mem_dc && s->hbm && s->width == w && s->height == h) return 1;
    dib_free(s);

    HDC ref = GetDC(NULL);
    if (!ref) return 0;
    s->mem_dc = CreateCompatibleDC(ref);
    ReleaseDC(NULL, ref);
    if (!s->mem_dc) return 0;

    BITMAPINFO bmi;
    memset(&bmi, 0, sizeof(bmi));
    bmi.bmiHeader.biSize = sizeof(BITMAPINFOHEADER);
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = h; /* 标准自底向上 24-bit BGR BMP（与 ffmpeg/GDI 零转换兼容） */
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 24;
    bmi.bmiHeader.biCompression = BI_RGB;

    s->hbm = CreateDIBSection(s->mem_dc, &bmi, DIB_RGB_COLORS, &s->bits, NULL, 0);
    if (!s->hbm || !s->bits) {
        dib_free(s);
        return 0;
    }
    s->old_obj = SelectObject(s->mem_dc, s->hbm);
    s->width = w;
    s->height = h;
    s->stride = (uint32_t)(((w * 3) + 3) & ~3);
    s->img_bytes = s->stride * (uint32_t)h;
    return 1;
}

static void write_u32le(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)(v & 0xFF);
    p[1] = (uint8_t)((v >> 8) & 0xFF);
    p[2] = (uint8_t)((v >> 16) & 0xFF);
    p[3] = (uint8_t)((v >> 24) & 0xFF);
}

static uint32_t read_u32le(const uint8_t *p) {
    return (uint32_t)p[0]
        | ((uint32_t)p[1] << 8)
        | ((uint32_t)p[2] << 16)
        | ((uint32_t)p[3] << 24);
}

static void write_u16le(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)(v & 0xFF);
    p[1] = (uint8_t)((v >> 8) & 0xFF);
}

static int send_error_frame(const char *msg) {
    uint32_t len = (uint32_t)strlen(msg);
    uint8_t hdr[16];
    memcpy(hdr, "AKFM", 4);
    write_u32le(hdr + 4, 0);
    write_u32le(hdr + 8, 0);
    write_u32le(hdr + 12, len);
    if (fwrite(hdr, 1, 16, stdout) != 16) return 0;
    if (len > 0 && fwrite(msg, 1, len, stdout) != len) return 0;
    fflush(stdout);
    return 1;
}

static int send_encoded_frame(uint32_t width, uint32_t height, const uint8_t *data, uint32_t len) {
    uint8_t hdr[16];
    memcpy(hdr, "AKFM", 4);
    write_u32le(hdr + 4, width);
    write_u32le(hdr + 8, height);
    write_u32le(hdr + 12, len);
    if (fwrite(hdr, 1, 16, stdout) != 16) return 0;
    if (len > 0 && fwrite(data, 1, len, stdout) != len) return 0;
    fflush(stdout);
    return 1;
}

static int send_bmp_frame(const DibSurface *s) {
    uint32_t bmp_size = 54u + s->img_bytes;
    uint8_t hdr[16 + 54];
    /* 16-byte AKFM 帧头 */
    memcpy(hdr, "AKFM", 4);
    write_u32le(hdr + 4, (uint32_t)s->width);
    write_u32le(hdr + 8, (uint32_t)s->height);
    write_u32le(hdr + 12, bmp_size);

    /* 14-byte BITMAPFILEHEADER */
    uint8_t *bf = hdr + 16;
    bf[0] = 'B';
    bf[1] = 'M';
    write_u32le(bf + 2, bmp_size);
    write_u16le(bf + 6, 0);
    write_u16le(bf + 8, 0);
    write_u32le(bf + 10, 54u);

    /* 40-byte BITMAPINFOHEADER */
    uint8_t *bi = bf + 14;
    memset(bi, 0, 40);
    write_u32le(bi + 0, 40u);
    write_u32le(bi + 4, (uint32_t)s->width);
    write_u32le(bi + 8, (uint32_t)s->height);
    write_u16le(bi + 12, 1u);
    write_u16le(bi + 14, 24u);
    write_u32le(bi + 16, 0u); /* BI_RGB */
    write_u32le(bi + 20, s->img_bytes);

    if (fwrite(hdr, 1, sizeof(hdr), stdout) != sizeof(hdr)) return 0;
    if (fwrite(s->bits, 1, s->img_bytes, stdout) != s->img_bytes) return 0;
    fflush(stdout);
    return 1;
}

static int send_png_frame(const DibSurface *s) {
    const char *err = NULL;
    if (!gdip_init(&err)) {
        return send_error_frame(err ? err : "gdiplus init failed");
    }
    void *gp_bmp = NULL;
    if (g_gdip.CreateBitmapFromHBITMAP(s->hbm, NULL, &gp_bmp) != 0 || !gp_bmp) {
        return send_error_frame("GdipCreateBitmapFromHBITMAP failed");
    }
    uint8_t *png_buf = NULL;
    uint32_t png_len = 0;
    int ok = gdip_save_image(gp_bmp, 'P', 0, &png_buf, &png_len, &err);
    g_gdip.DisposeImage(gp_bmp);
    if (!ok) {
        return send_error_frame(err ? err : "PNG encode failed");
    }
    int sent = send_encoded_frame((uint32_t)s->width, (uint32_t)s->height, png_buf, png_len);
    free(png_buf);
    return sent;
}

static int capture_wgc_once(HWND hwnd, int require_borderless, WgcCtx *w, DibSurface *client_surf, const char **err_out) {
    if (!wgc_init(w, hwnd, require_borderless, err_out)) {
        return 0;
    }

    /* 尽量排空帧池仅取最新帧；若当前画面静止无新帧且已有上一帧缓存，直接复用上一帧保持稳定帧率 */
    WgcFrame *latest = NULL;
    for (int drain = 0; drain < 8; drain++) {
        WgcFrame *next = NULL;
        HRESULT hr = w->pool->lpVtbl->TryGetNextFrame(w->pool, (void **)&next);
        if (FAILED(hr) || !next) break;
        if (latest) wgc_close_release(latest);
        latest = next;
    }

    if (!latest && !w->has_last_frame) {
        for (int wait_i = 0; wait_i < 150; wait_i++) {
            Sleep(10);
            if (!IsWindow(hwnd)) {
                *err_out = "window closed";
                wgc_shutdown(w);
                return 0;
            }
            if (IsIconic(hwnd)) {
                *err_out = "window minimized";
                return 0;
            }
            WgcFrame *next = NULL;
            HRESULT hr = w->pool->lpVtbl->TryGetNextFrame(w->pool, (void **)&next);
            if (SUCCEEDED(hr) && next) {
                latest = next;
                break;
            }
        }
    }

    if (!latest) {
        if (w->has_last_frame && client_surf->bits && client_surf->width > 0 && client_surf->height > 0) {
            return 1;
        }
        *err_out = "WGC no frame arrived";
        return 0;
    }

    AK_SizeInt32 csz = { 0, 0 };
    latest->lpVtbl->get_ContentSize(latest, &csz);

    IUnknown *surf = NULL;
    HRESULT hr = latest->lpVtbl->get_Surface(latest, (void **)&surf);
    if (FAILED(hr) || !surf) {
        wgc_close_release(latest);
        *err_out = "WGC get_Surface failed";
        return 0;
    }

    WgcDxgiAccess *acc = NULL;
    hr = surf->lpVtbl->QueryInterface(surf, &AK_IID_IDirect3DDxgiInterfaceAccess, (void **)&acc);
    surf->lpVtbl->Release(surf);
    if (FAILED(hr) || !acc) {
        wgc_close_release(latest);
        *err_out = "WGC QueryInterface(DxgiAccess) failed";
        return 0;
    }

    ID3D11Texture2D *tex = NULL;
    hr = acc->lpVtbl->GetInterface(acc, &AK_IID_ID3D11Texture2D, (void **)&tex);
    acc->lpVtbl->Release(acc);
    if (FAILED(hr) || !tex) {
        wgc_close_release(latest);
        *err_out = "WGC GetInterface(ID3D11Texture2D) failed";
        return 0;
    }

    D3D11_TEXTURE2D_DESC desc;
    tex->lpVtbl->GetDesc(tex, &desc);

    int content_w = (csz.Width > 0 && (UINT)csz.Width <= desc.Width) ? csz.Width : (int)desc.Width;
    int content_h = (csz.Height > 0 && (UINT)csz.Height <= desc.Height) ? csz.Height : (int)desc.Height;

    /* 窗口尺寸变化（全屏/窗口切换或拖动缩放）时同步重建 FramePool */
    if (csz.Width > 0 && csz.Height > 0 && (csz.Width != w->pool_w || csz.Height != w->pool_h)) {
        if (SUCCEEDED(w->pool->lpVtbl->Recreate(w->pool, w->rt_dev, 87, 3, csz))) {
            w->pool_w = csz.Width;
            w->pool_h = csz.Height;
        }
    }

    /* 计算窗口真实画面区域在 WGC 帧中的裁切矩形（窗口化自动去掉标题栏/模拟器顶栏与边框，全屏则为 0,0 整幅） */
    int ox = 0, oy = 0, cw = content_w, ch = content_h;
    RECT rc_content;
    RECT rc_ext;
    if (resolve_content_rect_screen(hwnd, &rc_content, NULL, 0)) {
        int raw_cw = (int)(rc_content.right - rc_content.left);
        int raw_ch = (int)(rc_content.bottom - rc_content.top);
        HRESULT hr_ext = DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &rc_ext, sizeof(rc_ext));
        if (FAILED(hr_ext)) {
            if (!GetWindowRect(hwnd, &rc_ext)) {
                rc_ext.left = rc_content.left;
                rc_ext.top = rc_content.top;
            }
        }
        if (raw_cw > 0 && raw_ch > 0) {
            int cand_ox = (int)(rc_content.left - rc_ext.left);
            int cand_oy = (int)(rc_content.top - rc_ext.top);
            if (cand_ox < 0) cand_ox = 0;
            if (cand_oy < 0) cand_oy = 0;
            if (cand_ox < content_w && cand_oy < content_h) {
                ox = cand_ox;
                oy = cand_oy;
                cw = (ox + raw_cw <= content_w) ? raw_cw : (content_w - ox);
                ch = (oy + raw_ch <= content_h) ? raw_ch : (content_h - oy);
            }
        }
    }

    int write_slot = w->staging_idx & 1;
    if (!w->staging[write_slot] || w->staging_w[write_slot] != desc.Width || w->staging_h[write_slot] != desc.Height) {
        if (w->staging[write_slot]) { w->staging[write_slot]->lpVtbl->Release(w->staging[write_slot]); w->staging[write_slot] = NULL; }
        D3D11_TEXTURE2D_DESC sdesc = desc;
        sdesc.Usage = D3D11_USAGE_STAGING;
        sdesc.BindFlags = 0;
        sdesc.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        sdesc.MiscFlags = 0;
        hr = w->d3d_dev->lpVtbl->CreateTexture2D(w->d3d_dev, &sdesc, NULL, &w->staging[write_slot]);
        if (FAILED(hr) || !w->staging[write_slot]) {
            tex->lpVtbl->Release(tex);
            wgc_close_release(latest);
            *err_out = "WGC CreateTexture2D(staging) failed";
            return 0;
        }
        w->staging_w[write_slot] = desc.Width;
        w->staging_h[write_slot] = desc.Height;
    }

    w->d3d_ctx->lpVtbl->CopyResource(w->d3d_ctx, (ID3D11Resource *)w->staging[write_slot], (ID3D11Resource *)tex);
    tex->lpVtbl->Release(tex);
    wgc_close_release(latest);

    w->staging_ox[write_slot] = ox;
    w->staging_oy[write_slot] = oy;
    w->staging_cw[write_slot] = cw;
    w->staging_ch[write_slot] = ch;
    w->staging_valid[write_slot] = 1;

    /* 优先读取上一帧已异步完成 DMA 传输的另一个 staging 槽位，避免立即 Map 当前槽位造成 GPU/DWM 同步停顿 */
    int other_slot = write_slot ^ 1;
    int read_slot = (w->staging_valid[other_slot] && w->staging[other_slot]) ? other_slot : write_slot;
    w->staging_idx = other_slot;

    int rox = w->staging_ox[read_slot];
    int roy = w->staging_oy[read_slot];
    int rcw = w->staging_cw[read_slot];
    int rch = w->staging_ch[read_slot];

    /* 若指定了目标上限分辨率（如 1280x720 / 1920x1080），在 C 侧读取纹理时顺手下采样：
     * 管道数据量直降 2x~4x（2K->720p 从 11MB 降到 2.7MB），同时省去 ffmpeg CPU 缩放开销。 */
    int out_w = rcw;
    int out_h = rch;
    if (w->max_w > 0 && w->max_h > 0 && (rcw > w->max_w || rch > w->max_h)) {
        double sx = (double)w->max_w / (double)rcw;
        double sy = (double)w->max_h / (double)rch;
        double sc = sx < sy ? sx : sy;
        out_w = (int)(rcw * sc + 0.5) & ~1;
        out_h = (int)(rch * sc + 0.5) & ~1;
        if (out_w < 2) out_w = 2;
        if (out_h < 2) out_h = 2;
    }

    if (out_w <= 0 || out_h <= 0 || !dib_ensure(client_surf, out_w, out_h)) {
        *err_out = "WGC client DIB failed";
        return 0;
    }

    D3D11_MAPPED_SUBRESOURCE mapped;
    hr = w->d3d_ctx->lpVtbl->Map(w->d3d_ctx, (ID3D11Resource *)w->staging[read_slot], 0, D3D11_MAP_READ, 0, &mapped);
    if (FAILED(hr) || !mapped.pData) {
        *err_out = "WGC Map staging texture failed";
        return 0;
    }

    const uint8_t *src_base = (const uint8_t *)mapped.pData;
    uint8_t *dst_base = (uint8_t *)client_surf->bits;
    uint32_t dst_stride = client_surf->stride;
    uint32_t row_bytes = (uint32_t)out_w * 3u;
    uint32_t pad_bytes = dst_stride - row_bytes;

    if (out_w == rcw && out_h == rch) {
        for (int dy = 0; dy < out_h; dy++) {
            int sy = roy + (out_h - 1 - dy);
            const uint8_t *src_row = src_base + (size_t)sy * (size_t)mapped.RowPitch + (size_t)rox * 4u;
            uint8_t *dst_row = dst_base + (size_t)dy * (size_t)dst_stride;
            for (int x = 0; x < out_w; x++) {
                dst_row[x * 3 + 0] = src_row[x * 4 + 0];
                dst_row[x * 3 + 1] = src_row[x * 4 + 1];
                dst_row[x * 3 + 2] = src_row[x * 4 + 2];
            }
            if (pad_bytes > 0) memset(dst_row + row_bytes, 0, pad_bytes);
        }
    } else if (rcw == out_w * 2 && rch == out_h * 2) {
        /* 精确 2x2 盒式滤波（如 2560x1440 -> 1280x720）：零锯齿且比原分辨率拷贝更快 */
        for (int dy = 0; dy < out_h; dy++) {
            int sy0 = roy + (out_h - 1 - dy) * 2;
            const uint8_t *r0 = src_base + (size_t)sy0 * (size_t)mapped.RowPitch + (size_t)rox * 4u;
            const uint8_t *r1 = r0 + (size_t)mapped.RowPitch;
            uint8_t *dst_row = dst_base + (size_t)dy * (size_t)dst_stride;
            for (int x = 0; x < out_w; x++) {
                int sx = x * 8;
                dst_row[x * 3 + 0] = (uint8_t)((r0[sx + 0] + r0[sx + 4] + r1[sx + 0] + r1[sx + 4] + 2) >> 2);
                dst_row[x * 3 + 1] = (uint8_t)((r0[sx + 1] + r0[sx + 5] + r1[sx + 1] + r1[sx + 5] + 2) >> 2);
                dst_row[x * 3 + 2] = (uint8_t)((r0[sx + 2] + r0[sx + 6] + r1[sx + 2] + r1[sx + 6] + 2) >> 2);
            }
            if (pad_bytes > 0) memset(dst_row + row_bytes, 0, pad_bytes);
        }
    } else {
        /* 通用定点双线性下采样（如 2560x1440 -> 1920x1080） */
        uint32_t step_x = (uint32_t)(((uint64_t)(rcw - 1) << 16) / (uint32_t)(out_w > 1 ? out_w - 1 : 1));
        uint32_t step_y = (uint32_t)(((uint64_t)(rch - 1) << 16) / (uint32_t)(out_h > 1 ? out_h - 1 : 1));
        for (int dy = 0; dy < out_h; dy++) {
            uint32_t fy = (uint32_t)(out_h - 1 - dy) * step_y;
            int iy0 = (int)(fy >> 16);
            int iy1 = iy0 + 1 < rch ? iy0 + 1 : iy0;
            uint32_t wy = (fy >> 8) & 0xFFu;
            uint32_t iwy = 256u - wy;
            const uint8_t *r0 = src_base + (size_t)(roy + iy0) * (size_t)mapped.RowPitch + (size_t)rox * 4u;
            const uint8_t *r1 = src_base + (size_t)(roy + iy1) * (size_t)mapped.RowPitch + (size_t)rox * 4u;
            uint8_t *dst_row = dst_base + (size_t)dy * (size_t)dst_stride;
            uint32_t fx = 0;
            for (int x = 0; x < out_w; x++, fx += step_x) {
                int ix0 = (int)(fx >> 16);
                int ix1 = ix0 + 1 < rcw ? ix0 + 1 : ix0;
                uint32_t wx = (fx >> 8) & 0xFFu;
                uint32_t iwx = 256u - wx;
                const uint8_t *p00 = r0 + (size_t)ix0 * 4u;
                const uint8_t *p01 = r0 + (size_t)ix1 * 4u;
                const uint8_t *p10 = r1 + (size_t)ix0 * 4u;
                const uint8_t *p11 = r1 + (size_t)ix1 * 4u;
                uint32_t w00 = iwx * iwy;
                uint32_t w01 = wx * iwy;
                uint32_t w10 = iwx * wy;
                uint32_t w11 = wx * wy;
                dst_row[x * 3 + 0] = (uint8_t)((p00[0] * w00 + p01[0] * w01 + p10[0] * w10 + p11[0] * w11 + 32768u) >> 16);
                dst_row[x * 3 + 1] = (uint8_t)((p00[1] * w00 + p01[1] * w01 + p10[1] * w10 + p11[1] * w11 + 32768u) >> 16);
                dst_row[x * 3 + 2] = (uint8_t)((p00[2] * w00 + p01[2] * w01 + p10[2] * w10 + p11[2] * w11 + 32768u) >> 16);
            }
            if (pad_bytes > 0) memset(dst_row + row_bytes, 0, pad_bytes);
        }
    }

    w->d3d_ctx->lpVtbl->Unmap(w->d3d_ctx, (ID3D11Resource *)w->staging[read_slot], 0);
    w->has_last_frame = 1;
    return 1;
}

static int capture_once(HWND hwnd, int method, WgcCtx *wgc, DibSurface *client_surf, DibSurface *full_surf, const char **err_out) {
    *err_out = "capture failed";
    if (!IsWindow(hwnd)) {
        *err_out = "window closed";
        return 0;
    }
    if (IsIconic(hwnd)) {
        *err_out = "window minimized";
        return 0;
    }

    if (method == METHOD_WGC || method == METHOD_WGC_COMPAT) {
        return capture_wgc_once(hwnd, method == METHOD_WGC ? 1 : 0, wgc, client_surf, err_out);
    }

    RECT rc_content;
    if (!resolve_content_rect_screen(hwnd, &rc_content, NULL, 0)) {
        *err_out = "GetClientRect failed";
        return 0;
    }
    int cw = (int)(rc_content.right - rc_content.left);
    int ch = (int)(rc_content.bottom - rc_content.top);
    if (cw <= 0 || ch <= 0) {
        *err_out = "empty client rect";
        return 0;
    }

    if (!dib_ensure(client_surf, cw, ch)) {
        *err_out = "CreateDIBSection failed";
        return 0;
    }

    if (method == METHOD_PRINT_WINDOW) {
        RECT raw_rc;
        POINT raw_pt = { 0, 0 };
        int raw_cw = cw, raw_ch = ch;
        int sub_ox = 0, sub_oy = 0;
        if (GetClientRect(hwnd, &raw_rc) && ClientToScreen(hwnd, &raw_pt)) {
            raw_cw = (int)(raw_rc.right - raw_rc.left);
            raw_ch = (int)(raw_rc.bottom - raw_rc.top);
            sub_ox = (int)(rc_content.left - raw_pt.x);
            sub_oy = (int)(rc_content.top - raw_pt.y);
            if (sub_ox < 0) sub_ox = 0;
            if (sub_oy < 0) sub_oy = 0;
        }
        if (raw_cw == cw && raw_ch == ch && sub_ox == 0 && sub_oy == 0) {
            memset(client_surf->bits, 0, client_surf->img_bytes);
            if (!PrintWindow(hwnd, client_surf->mem_dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT)) {
                if (!PrintWindow(hwnd, client_surf->mem_dc, PW_CLIENTONLY)) {
                    *err_out = "PrintWindow client failed";
                    return 0;
                }
            }
            return 1;
        }
        if (raw_cw <= 0 || raw_ch <= 0 || !dib_ensure(full_surf, raw_cw, raw_ch)) {
            *err_out = "client crop DIB failed";
            return 0;
        }
        memset(full_surf->bits, 0, full_surf->img_bytes);
        if (!PrintWindow(hwnd, full_surf->mem_dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT)) {
            if (!PrintWindow(hwnd, full_surf->mem_dc, PW_CLIENTONLY)) {
                *err_out = "PrintWindow client failed";
                return 0;
            }
        }
        if (!BitBlt(client_surf->mem_dc, 0, 0, cw, ch, full_surf->mem_dc, sub_ox, sub_oy, SRCCOPY)) {
            *err_out = "BitBlt client crop failed";
            return 0;
        }
        return 1;
    }

    if (method == METHOD_PRINT_WINDOW_FULL) {
        RECT wr;
        if (!GetWindowRect(hwnd, &wr)) {
            *err_out = "GetWindowRect failed";
            return 0;
        }
        int ww = wr.right - wr.left;
        int wh = wr.bottom - wr.top;
        if (ww <= 0 || wh <= 0 || !dib_ensure(full_surf, ww, wh)) {
            *err_out = "full window DIB failed";
            return 0;
        }
        memset(full_surf->bits, 0, full_surf->img_bytes);
        if (!PrintWindow(hwnd, full_surf->mem_dc, PW_RENDERFULLCONTENT)) {
            if (!PrintWindow(hwnd, full_surf->mem_dc, 0)) {
                *err_out = "PrintWindow full failed";
                return 0;
            }
        }
        int ox = (int)(rc_content.left - wr.left);
        int oy = (int)(rc_content.top - wr.top);
        if (ox < 0) ox = 0;
        if (oy < 0) oy = 0;
        if (!BitBlt(client_surf->mem_dc, 0, 0, cw, ch, full_surf->mem_dc, ox, oy, SRCCOPY)) {
            *err_out = "BitBlt crop failed";
            return 0;
        }
        return 1;
    }

    if (method == METHOD_SCREEN_DC) {
        HDC sdc = GetDC(NULL);
        if (!sdc) {
            *err_out = "GetDC(NULL) failed";
            return 0;
        }
        BOOL ok = BitBlt(client_surf->mem_dc, 0, 0, cw, ch, sdc, rc_content.left, rc_content.top, SRCCOPY | CAPTUREBLT);
        ReleaseDC(NULL, sdc);
        if (!ok) {
            *err_out = "ScreenDC BitBlt failed";
            return 0;
        }
        return 1;
    }

    if (method == METHOD_GDI) {
        POINT raw_pt = { 0, 0 };
        int sub_ox = 0, sub_oy = 0;
        if (ClientToScreen(hwnd, &raw_pt)) {
            sub_ox = (int)(rc_content.left - raw_pt.x);
            sub_oy = (int)(rc_content.top - raw_pt.y);
            if (sub_ox < 0) sub_ox = 0;
            if (sub_oy < 0) sub_oy = 0;
        }
        HDC wdc = GetDC(hwnd);
        if (!wdc) {
            *err_out = "GetDC(hwnd) failed";
            return 0;
        }
        BOOL ok = BitBlt(client_surf->mem_dc, 0, 0, cw, ch, wdc, sub_ox, sub_oy, SRCCOPY);
        ReleaseDC(hwnd, wdc);
        if (!ok) {
            *err_out = "GDI BitBlt failed";
            return 0;
        }
        return 1;
    }

    *err_out = "unknown capture method";
    return 0;
}

static int parse_method(const char *s) {
    if (!s || !s[0]) return METHOD_WGC;
    if (_stricmp(s, "WGC") == 0) return METHOD_WGC;
    if (_stricmp(s, "WGCCompat") == 0) return METHOD_WGC_COMPAT;
    if (_stricmp(s, "PrintWindow") == 0 || _stricmp(s, "Background") == 0 || _stricmp(s, "FramePool") == 0) {
        return METHOD_PRINT_WINDOW;
    }
    if (_stricmp(s, "PrintWindowFull") == 0) return METHOD_PRINT_WINDOW_FULL;
    if (_stricmp(s, "ScreenDC") == 0 || _stricmp(s, "DXGI_DesktopDup_Window") == 0) return METHOD_SCREEN_DC;
    if (_stricmp(s, "GDI") == 0) return METHOD_GDI;
    return METHOD_WGC;
}

static int cmd_capture(const char *hwnd_str, int method, int target_fps, int max_w, int max_h) {
    char *endp = NULL;
    unsigned long long raw = strtoull(hwnd_str, &endp, 0);
    if (!endp || *endp != '\0' || raw == 0) {
        fprintf(stderr, "invalid hwnd: %s\n", hwnd_str);
        return 2;
    }
    HWND hwnd = (HWND)(uintptr_t)raw;
    if (!IsWindow(hwnd)) {
        fprintf(stderr, "window not found: %s\n", hwnd_str);
        return 3;
    }

    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);

    DibSurface client_surf;
    DibSurface full_surf;
    WgcCtx wgc;
    memset(&client_surf, 0, sizeof(client_surf));
    memset(&full_surf, 0, sizeof(full_surf));
    memset(&wgc, 0, sizeof(wgc));
    wgc.target_fps = target_fps > 0 ? target_fps : 20;
    wgc.max_w = max_w > 0 ? max_w : 0;
    wgc.max_h = max_h > 0 ? max_h : 0;

    int cur_method = method;
    int ch;
    while ((ch = fgetc(stdin)) != EOF) {
        if (ch == 'Q' || ch == 'q') break;
        if (ch == 'S' || ch == 's') {
            wgc_shutdown(&wgc);
            if (!send_encoded_frame(1, 1, NULL, 0)) break;
            continue;
        }
        int want_png = 0;
        if (ch >= '0' && ch <= '5') {
            int next_method = ch - '0';
            if (next_method != cur_method && wgc.ready) {
                wgc_shutdown(&wgc);
            }
            cur_method = next_method;
        } else if (ch == 'P' || ch == 'p') {
            want_png = 1;
        } else if (ch != 'G' && ch != 'g') {
            continue;
        }
        const char *err = NULL;
        if (capture_once(hwnd, cur_method, &wgc, &client_surf, &full_surf, &err)) {
            int ok = want_png ? send_png_frame(&client_surf) : send_bmp_frame(&client_surf);
            if (!ok) break;
        } else {
            if (!send_error_frame(err ? err : "capture failed")) break;
        }
    }

    wgc_shutdown(&wgc);
    dib_free(&client_surf);
    dib_free(&full_surf);
    gdip_shutdown();
    return 0;
}

/* ---------- 模式 3/4：单次 stdin→stdout 编码 ---------- */
static uint8_t *read_all_stdin(uint32_t *out_len) {
    *out_len = 0;
    size_t cap = 65536;
    size_t len = 0;
    uint8_t *buf = (uint8_t *)malloc(cap);
    if (!buf) return NULL;

    for (;;) {
        if (len + 32768 > cap) {
            if (cap >= (256u * 1024u * 1024u)) {
                free(buf);
                return NULL;
            }
            cap *= 2;
            uint8_t *next = (uint8_t *)realloc(buf, cap);
            if (!next) {
                free(buf);
                return NULL;
            }
            buf = next;
        }
        size_t got = fread(buf + len, 1, cap - len, stdin);
        if (got == 0) break;
        len += got;
    }
    *out_len = (uint32_t)len;
    return buf;
}

static int cmd_encode_once(char fmt, uint32_t target_w, uint32_t target_h, int quality) {
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);

    uint32_t in_len = 0;
    uint8_t *in_buf = read_all_stdin(&in_len);
    if (!in_buf || in_len == 0) {
        free(in_buf);
        fprintf(stderr, "empty stdin image\n");
        return 2;
    }

    uint8_t *out_buf = NULL;
    uint32_t out_len = 0;
    const char *err = NULL;
    int ok = gdip_encode_memory(in_buf, in_len, fmt, target_w, target_h, quality, NULL, NULL, &out_buf, &out_len, &err);
    free(in_buf);
    if (!ok) {
        fprintf(stderr, "encode failed: %s\n", err ? err : "unknown");
        gdip_shutdown();
        return 3;
    }

    int written = (fwrite(out_buf, 1, out_len, stdout) == out_len);
    fflush(stdout);
    free(out_buf);
    gdip_shutdown();
    return written ? 0 : 4;
}

/* ---------- 模式 5：常驻二进制编码管线 (--encode-stream) ---------- */
static int read_exact(uint8_t *buf, size_t n) {
    size_t off = 0;
    while (off < n) {
        size_t got = fread(buf + off, 1, n - off, stdin);
        if (got == 0) return 0;
        off += got;
    }
    return 1;
}

static int cmd_encode_stream(void) {
    _setmode(_fileno(stdin), _O_BINARY);
    _setmode(_fileno(stdout), _O_BINARY);

    const char *init_err = NULL;
    if (!gdip_init(&init_err)) {
        fprintf(stderr, "gdiplus init failed: %s\n", init_err ? init_err : "unknown");
        return 2;
    }

    uint8_t *in_buf = NULL;
    size_t in_cap = 0;
    uint8_t hdr[20];

    while (read_exact(hdr, sizeof(hdr))) {
        if (memcmp(hdr, "AKEN", 4) != 0) {
            send_error_frame("invalid encode stream header");
            break;
        }
        char fmt = (char)hdr[4];
        int quality = (int)hdr[5];
        uint32_t target_w = read_u32le(hdr + 8);
        uint32_t target_h = read_u32le(hdr + 12);
        uint32_t in_len = read_u32le(hdr + 16);
        if (in_len == 0) break; /* 优雅退出 */
        if (in_len > (128u * 1024u * 1024u)) {
            send_error_frame("frame too large");
            break;
        }
        if (in_len > in_cap) {
            uint8_t *next = (uint8_t *)realloc(in_buf, in_len);
            if (!next) {
                send_error_frame("out of memory");
                break;
            }
            in_buf = next;
            in_cap = in_len;
        }
        if (!read_exact(in_buf, in_len)) break;

        uint32_t out_w = 0, out_h = 0, out_len = 0;
        uint8_t *out_buf = NULL;
        const char *err = NULL;
        if (gdip_encode_memory(in_buf, in_len, fmt, target_w, target_h, quality, &out_w, &out_h, &out_buf, &out_len, &err)) {
            int sent = send_encoded_frame(out_w, out_h, out_buf, out_len);
            free(out_buf);
            if (!sent) break;
        } else {
            if (!send_error_frame(err ? err : "encode failed")) break;
        }
    }

    free(in_buf);
    gdip_shutdown();
    return 0;
}

/* ---------- 模式 6：原生常驻窗口几何与光标采样 (--watch) ---------- */
static int parse_hwnd_arg(const char *s, HWND *out) {
    if (!s || !s[0]) return 0;
    int base = 10;
    const char *p = s;
    if (p[0] == '0' && (p[1] == 'x' || p[1] == 'X')) {
        base = 16;
        p += 2;
        if (!p[0]) return 0;
        for (const char *q = p; *q; q++) {
            int ok = (*q >= '0' && *q <= '9') || (*q >= 'a' && *q <= 'f') || (*q >= 'A' && *q <= 'F');
            if (!ok) return 0;
        }
    } else {
        for (const char *q = p; *q; q++) {
            if (*q < '0' || *q > '9') return 0;
        }
    }
    errno = 0;
    char *endp = NULL;
    unsigned long long raw = strtoull(p, &endp, base);
    if (errno == ERANGE || !endp || *endp != '\0' || raw == 0) return 0;
    *out = (HWND)(uintptr_t)raw;
    return 1;
}

static int cmd_watch(const char *hwnd_str, const char *sidebar_str) {
    HWND target = NULL;
    if (!parse_hwnd_arg(hwnd_str, &target)) {
        fprintf(stderr, "invalid hwnd: %s\n", hwnd_str ? hwnd_str : "");
        return 2;
    }
    HWND sidebar = NULL;
    if (sidebar_str && sidebar_str[0]) {
        if (!parse_hwnd_arg(sidebar_str, &sidebar)) {
            fprintf(stderr, "invalid sidebar hwnd: %s\n", sidebar_str);
            return 2;
        }
    }

    _setmode(_fileno(stdout), _O_BINARY);

    int has_last_cur = 0;
    LONG last_cur_x = 0;
    LONG last_cur_y = 0;
    int last_vis = -1;
    int last_min = -1;
    unsigned long long last_fg = 0;
    unsigned long long cached_fg_meta_hwnd = 0;
    char cached_fg_class[256] = {0};
    char cached_fg_proc[128] = {0};
    RECT last_rect = {0, 0, 0, 0};
    int last_has_client = -1;
    RECT last_client = {0, 0, 0, 0};
    unsigned long long tick = 0;

    for (;;) {
        if (!IsWindow(target)) {
            fputs("{\"exists\":false}\n", stdout);
            fflush(stdout);
            return 0;
        }

        int visible = IsWindowVisible(target) ? 1 : 0;
        int minimized = IsIconic(target) ? 1 : 0;
        HWND fg_hwnd = GetForegroundWindow();
        unsigned long long fg = (unsigned long long)(uintptr_t)fg_hwnd;
        unsigned long long target_u64 = (unsigned long long)(uintptr_t)target;

        RECT target_rect = {0, 0, 0, 0};
        if (!GetWindowRect(target, &target_rect)) {
            if (!IsWindow(target)) {
                fputs("{\"exists\":false}\n", stdout);
                fflush(stdout);
                return 0;
            }
            fprintf(stderr, "GetWindowRect failed\n");
            return 3;
        }
        RECT frame_rect = {0, 0, 0, 0};
        if (DwmGetWindowAttribute(target, DWMWA_EXTENDED_FRAME_BOUNDS, &frame_rect, sizeof(frame_rect)) == S_OK) {
            target_rect = frame_rect;
        }

        RECT client_screen = {0, 0, 0, 0};
        wchar_t client_src_w[64] = {0};
        int has_client = (!minimized && visible)
            ? resolve_content_rect_screen(target, &client_screen, client_src_w, (int)(sizeof(client_src_w) / sizeof(client_src_w[0])))
            : 0;

        POINT cur_pt = {0, 0};
        int has_cur = GetCursorPos(&cur_pt) ? 1 : 0;
        int cur_moved = has_cur && (!has_last_cur || cur_pt.x != last_cur_x || cur_pt.y != last_cur_y);
        int state_changed =
            (visible != last_vis) ||
            (minimized != last_min) ||
            (fg != last_fg) ||
            (target_rect.left != last_rect.left) ||
            (target_rect.top != last_rect.top) ||
            (target_rect.right != last_rect.right) ||
            (target_rect.bottom != last_rect.bottom) ||
            (has_client != last_has_client) ||
            (has_client && (
                client_screen.left != last_client.left ||
                client_screen.top != last_client.top ||
                client_screen.right != last_client.right ||
                client_screen.bottom != last_client.bottom));

        if (tick == 0 || cur_moved || state_changed || (tick % 6ULL == 0)) {
            if (has_cur) {
                has_last_cur = 1;
                last_cur_x = cur_pt.x;
                last_cur_y = cur_pt.y;
            }
            last_vis = visible;
            last_min = minimized;
            last_fg = fg;
            last_rect = target_rect;
            last_has_client = has_client;
            if (has_client) last_client = client_screen;

            if (fg != 0 && fg != target_u64 && fg != cached_fg_meta_hwnd) {
                cached_fg_meta_hwnd = fg;
                cached_fg_class[0] = '\0';
                cached_fg_proc[0] = '\0';
                wchar_t fg_cls_w[128];
                int flen = GetClassNameW(fg_hwnd, fg_cls_w, (int)(sizeof(fg_cls_w) / sizeof(fg_cls_w[0])));
                if (flen > 0) {
                    fg_cls_w[sizeof(fg_cls_w) / sizeof(fg_cls_w[0]) - 1] = L'\0';
                    wide_to_utf8(fg_cls_w, cached_fg_class, (int)sizeof(cached_fg_class));
                }
                get_window_process_basename(fg_hwnd, cached_fg_proc, (int)sizeof(cached_fg_proc));
            }

            int has_sidebar = 0;
            RECT sb_outer = {0, 0, 0, 0};
            RECT sb_vis = {0, 0, 0, 0};
            if (sidebar && IsWindow(sidebar) && !IsIconic(sidebar)) {
                if (GetWindowRect(sidebar, &sb_outer) &&
                    DwmGetWindowAttribute(sidebar, DWMWA_EXTENDED_FRAME_BOUNDS, &sb_vis, sizeof(sb_vis)) == S_OK) {
                    has_sidebar = 1;
                }
            }

            int n = fprintf(
                stdout,
                "{\"exists\":true,\"visible\":%s,\"minimized\":%s,\"foreground\":\"%llu\",\"x\":%ld,\"y\":%ld,\"width\":%ld,\"height\":%ld",
                visible ? "true" : "false",
                minimized ? "true" : "false",
                fg,
                (long)target_rect.left,
                (long)target_rect.top,
                (long)(target_rect.right - target_rect.left),
                (long)(target_rect.bottom - target_rect.top));
            if (n < 0) return 0;

            if (fg != 0 && fg != target_u64) {
                if (cached_fg_class[0]) {
                    fputs(",\"fgClass\":", stdout);
                    print_json_escaped(cached_fg_class);
                }
                if (cached_fg_proc[0]) {
                    fputs(",\"fgProc\":", stdout);
                    print_json_escaped(cached_fg_proc);
                }
            }

            if (has_client) {
                int client_w = (int)(client_screen.right - client_screen.left);
                int client_h = (int)(client_screen.bottom - client_screen.top);
                if (fprintf(stdout,
                            ",\"client\":{\"x\":%ld,\"y\":%ld,\"width\":%d,\"height\":%d}",
                            (long)client_screen.left, (long)client_screen.top, client_w, client_h) < 0) {
                    return 0;
                }
                if (client_src_w[0]) {
                    char src_u8[128];
                    if (wide_to_utf8(client_src_w, src_u8, (int)sizeof(src_u8)) > 0) {
                        fputs(",\"clientSource\":", stdout);
                        print_json_escaped(src_u8);
                    }
                }
            }
            if (has_cur) {
                if (fprintf(stdout, ",\"cursor\":{\"x\":%ld,\"y\":%ld}", (long)cur_pt.x, (long)cur_pt.y) < 0) {
                    return 0;
                }
            }
            if (has_sidebar) {
                if (fprintf(stdout,
                            ",\"sidebarFrame\":{\"outer\":{\"x\":%ld,\"y\":%ld,\"width\":%ld,\"height\":%ld},"
                            "\"visible\":{\"x\":%ld,\"y\":%ld,\"width\":%ld,\"height\":%ld}}",
                            (long)sb_outer.left, (long)sb_outer.top,
                            (long)(sb_outer.right - sb_outer.left), (long)(sb_outer.bottom - sb_outer.top),
                            (long)sb_vis.left, (long)sb_vis.top,
                            (long)(sb_vis.right - sb_vis.left), (long)(sb_vis.bottom - sb_vis.top)) < 0) {
                    return 0;
                }
            }
            if (fputs("}\n", stdout) == EOF || fflush(stdout) != 0) {
                return 0;
            }
        }

        tick++;
        Sleep(25);
    }
}

int main(int argc, char **argv) {
    enable_dpi_awareness();

    if (argc < 2) {
        fprintf(stderr,
            "usage: ak-win --list | --watch <hwnd> [--sidebar <hwnd>] | --capture <hwnd> [--method WGC|PrintWindow|PrintWindowFull|WGCCompat|ScreenDC|GDI] "
            "| --encode-png | --encode-jpeg <w> <h> <quality> | --encode-stream | --version\n");
        return 1;
    }
    if (strcmp(argv[1], "--version") == 0 || strcmp(argv[1], "-V") == 0) {
        printf("ak-win %s\n", AK_WIN_VERSION);
        return 0;
    }
    if (strcmp(argv[1], "--list") == 0) {
        return cmd_list();
    }
    if (strcmp(argv[1], "--watch") == 0) {
        if (argc < 3) {
            fprintf(stderr, "missing hwnd\n");
            return 1;
        }
        const char *sidebar_arg = NULL;
        for (int i = 3; i < argc; i++) {
            if (strcmp(argv[i], "--sidebar") == 0 && i + 1 < argc) {
                sidebar_arg = argv[++i];
            }
        }
        return cmd_watch(argv[2], sidebar_arg);
    }
    if (strcmp(argv[1], "--capture") == 0) {
        if (argc < 3) {
            fprintf(stderr, "missing hwnd\n");
            return 1;
        }
        int method = METHOD_WGC;
        int target_fps = 20;
        int max_w = 0;
        int max_h = 0;
        for (int i = 3; i < argc; i++) {
            if (strcmp(argv[i], "--method") == 0 && i + 1 < argc) {
                method = parse_method(argv[++i]);
            } else if (strcmp(argv[i], "--fps") == 0 && i + 1 < argc) {
                target_fps = atoi(argv[++i]);
            } else if (strcmp(argv[i], "--size") == 0 && i + 2 < argc) {
                max_w = atoi(argv[++i]);
                max_h = atoi(argv[++i]);
            }
        }
        return cmd_capture(argv[2], method, target_fps, max_w, max_h);
    }
    if (strcmp(argv[1], "--encode-png") == 0) {
        return cmd_encode_once('P', 0, 0, 0);
    }
    if (strcmp(argv[1], "--encode-jpeg") == 0) {
        uint32_t w = argc >= 3 ? (uint32_t)strtoul(argv[2], NULL, 10) : 0;
        uint32_t h = argc >= 4 ? (uint32_t)strtoul(argv[3], NULL, 10) : 0;
        int q = argc >= 5 ? atoi(argv[4]) : 82;
        return cmd_encode_once('J', w, h, q);
    }
    if (strcmp(argv[1], "--encode-stream") == 0) {
        return cmd_encode_stream();
    }
    fprintf(stderr, "unknown argument: %s\n", argv[1]);
    return 1;
}
