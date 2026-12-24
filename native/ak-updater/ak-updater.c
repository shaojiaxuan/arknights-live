/*
 * ak-updater.c — Arknights Live 原生退出后增量更新替换与回滚器（Windows x64, C11）
 *
 * 设计目标：
 *   1. 零 PowerShell / 零 .ps1 脚本 / 零外部 DLL，仅调用 Win32 kernel32 + shell32 Unicode API；
 *   2. 严格路径穿越、盘符根/目录重叠、保留设备名与 NTFS 重解析点（符号链接/联接）防护；
 *   3. 等待父进程退出（校验进程映像防 PID 复用误等）→ 预检全部暂存文件 →
 *      按序号独立备份 + 复制到临时文件后原子替换（全程保留 STAGE_DIR 完好，支持回滚后直接重试）；
 *   4. 任意文件失败立即按逆序完整回滚至更新前状态，不留半残目录；
 *   5. 成功后清理备份与暂存目录，并按计划重新启动主程序。
 *
 * 用法：
 *   ak-updater.exe --version
 *   ak-updater.exe --plan <utf8-plan-file> [--log <utf8-log-file>] [--wait-timeout-ms <ms>]
 */

#ifndef UNICODE
#define UNICODE
#endif
#ifndef _UNICODE
#define _UNICODE
#endif
#define WIN32_LEAN_AND_MEAN

#include <windows.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdbool.h>
#include <string.h>
#include <wchar.h>
#include <wctype.h>
#include <stdarg.h>

#define AK_UPDATER_VERSION "0.1.1"
#define MAX_RESTART_ARGS 16
#define DEFAULT_WAIT_TIMEOUT_MS 20000
#define MAX_WAIT_TIMEOUT_MS 120000
#define DEFAULT_RETRY_ATTEMPTS 15
#define DEFAULT_RETRY_DELAY_MS 200

typedef enum {
    OP_APPLY = 0,
    OP_REMOVE = 1,
} op_kind_t;

typedef struct {
    op_kind_t kind;
    wchar_t *rel; /* normalized backslash relative path under resources */
} plan_op_t;

typedef struct {
    op_kind_t kind;
    wchar_t *rel;
    wchar_t *backup_path; /* unique per-op backup path under BACKUP_DIR, or NULL */
} applied_op_t;

typedef struct {
    int version;
    DWORD pid;
    DWORD wait_timeout_ms;
    DWORD retry_attempts;
    DWORD retry_delay_ms;
    bool restart_on_fail;
    bool cleanup_stage;
    wchar_t *resources_dir;
    wchar_t *stage_dir;
    wchar_t *backup_dir;
    wchar_t *restart_exe;
    wchar_t *restart_args[MAX_RESTART_ARGS];
    size_t restart_arg_count;
    wchar_t *log_file;
    wchar_t *status_file;
    plan_op_t *ops;
    size_t op_count;
    size_t op_cap;
} update_plan_t;

static HANDLE g_log_handle = INVALID_HANDLE_VALUE;

static wchar_t *utf8_to_wide(const char *s, int len) {
    if (!s) return NULL;
    int needed = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s, len, NULL, 0);
    if (needed <= 0) {
        return NULL;
    }
    wchar_t *w = (wchar_t *)calloc((size_t)needed + 1, sizeof(wchar_t));
    if (!w) return NULL;
    if (MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, s, len, w, needed) <= 0) {
        free(w);
        return NULL;
    }
    w[needed] = L'\0';
    return w;
}

static char *wide_to_utf8(const wchar_t *w) {
    if (!w) return NULL;
    int needed = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    if (needed <= 0) {
        return (char *)calloc(1, 1);
    }
    char *s = (char *)calloc((size_t)needed + 1, 1);
    if (!s) return NULL;
    WideCharToMultiByte(CP_UTF8, 0, w, -1, s, needed, NULL, NULL);
    return s;
}

static wchar_t *wdup(const wchar_t *s) {
    if (!s) return NULL;
    size_t n = wcslen(s);
    wchar_t *p = (wchar_t *)malloc((n + 1) * sizeof(wchar_t));
    if (!p) return NULL;
    memcpy(p, s, (n + 1) * sizeof(wchar_t));
    return p;
}

static bool path_is_directory(const wchar_t *p);

static bool ensure_parent_dirs(const wchar_t *file_path) {
    if (!file_path || !file_path[0]) return false;
    wchar_t *copy = wdup(file_path);
    if (!copy) return false;
    for (wchar_t *p = copy; *p; p++) {
        if (*p == L'/') *p = L'\\';
    }
    wchar_t *last = wcsrchr(copy, L'\\');
    if (!last || last == copy) {
        free(copy);
        return true;
    }
    *last = L'\0';

    /* Skip drive prefix like C:\ or UNC prefix \\server\share */
    wchar_t *start = copy;
    if (copy[0] == L'\\' && copy[1] == L'\\') {
        wchar_t *s1 = wcschr(copy + 2, L'\\');
        wchar_t *s2 = s1 ? wcschr(s1 + 1, L'\\') : NULL;
        start = s2 ? (s2 + 1) : (copy + wcslen(copy));
    } else if (copy[0] && copy[1] == L':') {
        start = copy + 2;
        if (*start == L'\\') start++;
    }

    for (wchar_t *p = start; *p; p++) {
        if (*p == L'\\') {
            *p = L'\0';
            if (copy[0]) {
                if (!CreateDirectoryW(copy, NULL)) {
                    DWORD err = GetLastError();
                    if (err != ERROR_ALREADY_EXISTS) {
                        free(copy);
                        return false;
                    }
                }
            }
            *p = L'\\';
        }
    }
    if (copy[0] && *start && !path_is_directory(copy)) {
        if (!CreateDirectoryW(copy, NULL)) {
            DWORD err = GetLastError();
            if (err != ERROR_ALREADY_EXISTS) {
                free(copy);
                return false;
            }
        }
    }
    free(copy);
    return true;
}

static void log_open(const wchar_t *path) {
    if (!path || !path[0]) return;
    if (g_log_handle != INVALID_HANDLE_VALUE) {
        CloseHandle(g_log_handle);
        g_log_handle = INVALID_HANDLE_VALUE;
    }
    ensure_parent_dirs(path);
    g_log_handle = CreateFileW(
        path,
        FILE_APPEND_DATA,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        NULL,
        OPEN_ALWAYS,
        FILE_ATTRIBUTE_NORMAL,
        NULL
    );
}

static void log_close(void) {
    if (g_log_handle != INVALID_HANDLE_VALUE) {
        CloseHandle(g_log_handle);
        g_log_handle = INVALID_HANDLE_VALUE;
    }
}

static void log_msg(const char *fmt, ...) {
    SYSTEMTIME st;
    GetLocalTime(&st);
    char body[2048];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(body, sizeof(body), fmt, ap);
    va_end(ap);
    body[sizeof(body) - 1] = '\0';

    char line[2300];
    int n = snprintf(
        line,
        sizeof(line),
        "[%04u-%02u-%02u %02u:%02u:%02u.%03u] %s\r\n",
        (unsigned)st.wYear, (unsigned)st.wMonth, (unsigned)st.wDay,
        (unsigned)st.wHour, (unsigned)st.wMinute, (unsigned)st.wSecond,
        (unsigned)st.wMilliseconds,
        body
    );
    if (n <= 0) return;
    size_t out_len = ((size_t)n < sizeof(line)) ? (size_t)n : (sizeof(line) - 1);
    DWORD written = 0;
    if (g_log_handle != INVALID_HANDLE_VALUE) {
        WriteFile(g_log_handle, line, (DWORD)out_len, &written, NULL);
    }
}

static void write_status_file(const wchar_t *path, const char *status, const char *detail, size_t applied, size_t removed) {
    if (!path || !path[0]) return;
    ensure_parent_dirs(path);
    HANDLE h = CreateFileW(
        path,
        GENERIC_WRITE,
        FILE_SHARE_READ,
        NULL,
        CREATE_ALWAYS,
        FILE_ATTRIBUTE_NORMAL,
        NULL
    );
    if (h == INVALID_HANDLE_VALUE) return;
    char buf[2048];
    int n = snprintf(
        buf,
        sizeof(buf),
        "status=%s\napplied=%lu\nremoved=%lu\ndetail=%s\n",
        status ? status : "unknown",
        (unsigned long)applied,
        (unsigned long)removed,
        detail ? detail : ""
    );
    if (n > 0) {
        size_t out_len = ((size_t)n < sizeof(buf)) ? (size_t)n : (sizeof(buf) - 1);
        DWORD written = 0;
        WriteFile(h, buf, (DWORD)out_len, &written, NULL);
    }
    CloseHandle(h);
}

static bool path_exists_file(const wchar_t *p) {
    DWORD attr = GetFileAttributesW(p);
    return (attr != INVALID_FILE_ATTRIBUTES) && ((attr & FILE_ATTRIBUTE_DIRECTORY) == 0);
}

static bool path_is_directory(const wchar_t *p) {
    DWORD attr = GetFileAttributesW(p);
    return (attr != INVALID_FILE_ATTRIBUTES) && ((attr & FILE_ATTRIBUTE_DIRECTORY) != 0);
}

static bool path_exists_any(const wchar_t *p) {
    return GetFileAttributesW(p) != INVALID_FILE_ATTRIBUTES;
}

static bool is_retryable_err(DWORD err) {
    return err == ERROR_SHARING_VIOLATION ||
           err == ERROR_LOCK_VIOLATION ||
           err == ERROR_ACCESS_DENIED ||
           err == ERROR_USER_MAPPED_FILE;
}

static wchar_t *join_path(const wchar_t *base, const wchar_t *rel) {
    size_t blen = wcslen(base);
    size_t rlen = wcslen(rel);
    while (blen > 0 && (base[blen - 1] == L'\\' || base[blen - 1] == L'/')) {
        if (blen == 3 && base[1] == L':') break;
        blen--;
    }
    wchar_t *out = (wchar_t *)malloc((blen + 1 + rlen + 1) * sizeof(wchar_t));
    if (!out) return NULL;
    memcpy(out, base, blen * sizeof(wchar_t));
    size_t pos = blen;
    if (pos > 0 && out[pos - 1] != L'\\' && out[pos - 1] != L'/') {
        out[pos++] = L'\\';
    }
    for (size_t i = 0; i < rlen; i++) {
        out[pos++] = (rel[i] == L'/') ? L'\\' : rel[i];
    }
    out[pos] = L'\0';
    return out;
}

static bool is_reserved_win32_segment(const wchar_t *seg, size_t len) {
    /* Strip extension after first '.' for Win32 device name check (e.g. CON.txt) */
    size_t base_len = 0;
    while (base_len < len && seg[base_len] != L'.') base_len++;
    if (base_len < 3 || base_len > 4) return false;

    wchar_t upper[5];
    for (size_t i = 0; i < base_len; i++) upper[i] = towupper(seg[i]);
    upper[base_len] = L'\0';

    if (wcscmp(upper, L"CON") == 0 || wcscmp(upper, L"PRN") == 0 ||
        wcscmp(upper, L"AUX") == 0 || wcscmp(upper, L"NUL") == 0) {
        return true;
    }
    if (base_len == 4 &&
        ((wcsncmp(upper, L"COM", 3) == 0) || (wcsncmp(upper, L"LPT", 3) == 0)) &&
        upper[3] >= L'1' && upper[3] <= L'9') {
        return true;
    }
    return false;
}

/* Reject absolute paths, drive prefixes, illegal Win32 chars, trailing dot/space, reserved names, and '..' */
static bool validate_and_normalize_rel(const wchar_t *raw, wchar_t **out_rel) {
    if (!raw || !raw[0]) return false;
    if (raw[0] == L'/' || raw[0] == L'\\') return false;
    size_t len = wcslen(raw);
    wchar_t *norm = (wchar_t *)malloc((len + 1) * sizeof(wchar_t));
    if (!norm) return false;

    size_t out_i = 0;
    size_t seg_start = 0;
    for (size_t i = 0; i <= len; i++) {
        wchar_t ch = raw[i];
        if (ch == L':' || ch == L'<' || ch == L'>' || ch == L'"' || ch == L'|' || ch == L'?' || ch == L'*') {
            free(norm);
            return false;
        }
        if (ch != L'\0' && ch < 0x20) {
            free(norm);
            return false;
        }
        bool is_sep = (ch == L'/' || ch == L'\\' || ch == L'\0');
        if (is_sep) {
            size_t seg_len = out_i - seg_start;
            if (seg_len == 0) {
                free(norm);
                return false;
            }
            if ((seg_len == 1 && norm[seg_start] == L'.') ||
                (seg_len == 2 && norm[seg_start] == L'.' && norm[seg_start + 1] == L'.')) {
                free(norm);
                return false;
            }
            wchar_t last_ch = norm[out_i - 1];
            if (last_ch == L'.' || last_ch == L' ') {
                free(norm);
                return false;
            }
            if (is_reserved_win32_segment(norm + seg_start, seg_len)) {
                free(norm);
                return false;
            }
            if (ch != L'\0') {
                norm[out_i++] = L'\\';
                seg_start = out_i;
            } else {
                norm[out_i] = L'\0';
            }
        } else {
            norm[out_i++] = ch;
        }
    }
    if (out_i == 0) {
        free(norm);
        return false;
    }
    *out_rel = norm;
    return true;
}

static wchar_t *canonicalize_abs_dir(const wchar_t *raw) {
    if (!raw || !raw[0]) return NULL;
    /* Reject Win32 device namespaces (\\?\ or \\.\) to prevent dirs_overlap / UNC root bypass */
    if (raw[0] == L'\\' && raw[1] == L'\\' && (raw[2] == L'?' || raw[2] == L'.')) {
        return NULL;
    }
    bool is_drive = iswalpha(raw[0]) && raw[1] == L':' && (raw[2] == L'\\' || raw[2] == L'/');
    bool is_unc = (raw[0] == L'\\' && raw[1] == L'\\');
    if (!is_drive && !is_unc) return NULL;

    DWORD need = GetFullPathNameW(raw, 0, NULL, NULL);
    if (need == 0 || need > 32768) return NULL;
    wchar_t *full = (wchar_t *)calloc((size_t)need + 1, sizeof(wchar_t));
    if (!full) return NULL;
    DWORD written = GetFullPathNameW(raw, need, full, NULL);
    if (written == 0 || written >= need) {
        free(full);
        return NULL;
    }
    for (wchar_t *p = full; *p; p++) {
        if (*p == L'/') *p = L'\\';
    }
    /* Strip trailing backslashes except for drive root X:\ */
    size_t n = wcslen(full);
    while (n > 3 && full[n - 1] == L'\\') {
        full[--n] = L'\0';
    }
    /* Reject drive root (C:\) or bare UNC server/share root (\\server\share) */
    if (n <= 3 && iswalpha(full[0]) && full[1] == L':') {
        free(full);
        return NULL;
    }
    if (full[0] == L'\\' && full[1] == L'\\') {
        wchar_t *s1 = wcschr(full + 2, L'\\');
        wchar_t *s2 = s1 ? wcschr(s1 + 1, L'\\') : NULL;
        if (!s2 || s2[1] == L'\0') {
            free(full);
            return NULL;
        }
    }
    return full;
}

static bool is_same_or_ancestor(const wchar_t *a, const wchar_t *b) {
    size_t alen = wcslen(a);
    size_t blen = wcslen(b);
    if (alen > blen) return false;
    if (_wcsnicmp(a, b, alen) != 0) return false;
    return b[alen] == L'\0' || b[alen] == L'\\';
}

static bool dirs_overlap(const wchar_t *a, const wchar_t *b) {
    return is_same_or_ancestor(a, b) || is_same_or_ancestor(b, a);
}

static void clear_readonly_attr(const wchar_t *p) {
    DWORD attr = GetFileAttributesW(p);
    if (attr != INVALID_FILE_ATTRIBUTES && (attr & FILE_ATTRIBUTE_READONLY)) {
        SetFileAttributesW(p, attr & ~FILE_ATTRIBUTE_READONLY);
    }
}

static bool move_or_copy_replace(
    const wchar_t *src,
    const wchar_t *dst,
    bool delete_src_on_copy,
    DWORD attempts,
    DWORD delay_ms,
    DWORD *last_err_out
) {
    if (path_is_directory(dst)) {
        if (last_err_out) *last_err_out = ERROR_ACCESS_DENIED;
        return false;
    }
    if (!ensure_parent_dirs(dst)) {
        if (last_err_out) *last_err_out = GetLastError();
        return false;
    }
    for (DWORD i = 0; i < attempts; i++) {
        clear_readonly_attr(dst);
        if (MoveFileExW(src, dst, MOVEFILE_REPLACE_EXISTING)) {
            return true;
        }
        DWORD err = GetLastError();
        if (err == ERROR_NOT_SAME_DEVICE) {
            if (CopyFileW(src, dst, FALSE)) {
                if (delete_src_on_copy) {
                    clear_readonly_attr(src);
                    if (!DeleteFileW(src)) {
                        DWORD del_err = GetLastError();
                        if (is_retryable_err(del_err) && i + 1 < attempts) {
                            Sleep(delay_ms);
                            continue;
                        }
                        if (last_err_out) *last_err_out = del_err;
                        return false;
                    }
                }
                return true;
            }
            err = GetLastError();
        }
        if (last_err_out) *last_err_out = err;
        if (!is_retryable_err(err) || i + 1 >= attempts) {
            return false;
        }
        Sleep(delay_ms);
    }
    return false;
}

/* Copy src -> dst via sibling temp file so STAGE_DIR stays 100% intact for retry on rollback */
static bool copy_atomic_replace(
    const wchar_t *src,
    const wchar_t *dst,
    DWORD attempts,
    DWORD delay_ms,
    DWORD *last_err_out
) {
    if (path_is_directory(dst)) {
        if (last_err_out) *last_err_out = ERROR_ACCESS_DENIED;
        return false;
    }
    if (!ensure_parent_dirs(dst)) {
        if (last_err_out) *last_err_out = GetLastError();
        return false;
    }
    size_t dlen = wcslen(dst);
    wchar_t *tmp = (wchar_t *)malloc((dlen + 16) * sizeof(wchar_t));
    if (!tmp) {
        if (last_err_out) *last_err_out = ERROR_OUTOFMEMORY;
        return false;
    }
    swprintf(tmp, dlen + 16, L"%ls.ak-tmp", dst);

    for (DWORD i = 0; i < attempts; i++) {
        clear_readonly_attr(tmp);
        if (!CopyFileW(src, tmp, FALSE)) {
            DWORD err = GetLastError();
            if (last_err_out) *last_err_out = err;
            if (!is_retryable_err(err) || i + 1 >= attempts) {
                free(tmp);
                return false;
            }
            Sleep(delay_ms);
            continue;
        }
        clear_readonly_attr(dst);
        if (MoveFileExW(tmp, dst, MOVEFILE_REPLACE_EXISTING)) {
            free(tmp);
            return true;
        }
        DWORD err = GetLastError();
        clear_readonly_attr(tmp);
        DeleteFileW(tmp);
        if (last_err_out) *last_err_out = err;
        if (!is_retryable_err(err) || i + 1 >= attempts) {
            free(tmp);
            return false;
        }
        Sleep(delay_ms);
    }
    free(tmp);
    return false;
}

static bool delete_file_retry(const wchar_t *p, DWORD attempts, DWORD delay_ms, DWORD *last_err_out) {
    for (DWORD i = 0; i < attempts; i++) {
        if (!path_exists_any(p)) return true;
        clear_readonly_attr(p);
        if (DeleteFileW(p)) return true;
        DWORD err = GetLastError();
        if (err == ERROR_FILE_NOT_FOUND || err == ERROR_PATH_NOT_FOUND) return true;
        if (last_err_out) *last_err_out = err;
        if (!is_retryable_err(err) || i + 1 >= attempts) return false;
        Sleep(delay_ms);
    }
    return false;
}

static void delete_dir_recursive_best_effort(const wchar_t *dir) {
    if (!dir || !dir[0]) return;
    DWORD attr = GetFileAttributesW(dir);
    if (attr == INVALID_FILE_ATTRIBUTES) return;
    if ((attr & FILE_ATTRIBUTE_DIRECTORY) == 0) {
        clear_readonly_attr(dir);
        DeleteFileW(dir);
        return;
    }
    /* Never recurse into NTFS junctions or directory symlinks */
    if (attr & FILE_ATTRIBUTE_REPARSE_POINT) {
        RemoveDirectoryW(dir);
        return;
    }

    size_t len = wcslen(dir);
    wchar_t *pattern = (wchar_t *)malloc((len + 4) * sizeof(wchar_t));
    if (!pattern) return;
    swprintf(pattern, len + 4, L"%ls\\*", dir);

    WIN32_FIND_DATAW fd;
    HANDLE h = FindFirstFileW(pattern, &fd);
    free(pattern);
    if (h != INVALID_HANDLE_VALUE) {
        do {
            if (wcscmp(fd.cFileName, L".") == 0 || wcscmp(fd.cFileName, L"..") == 0) continue;
            wchar_t *child = join_path(dir, fd.cFileName);
            if (!child) continue;
            if (fd.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) {
                if (fd.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT) {
                    RemoveDirectoryW(child);
                } else {
                    delete_dir_recursive_best_effort(child);
                }
            } else {
                clear_readonly_attr(child);
                DeleteFileW(child);
            }
            free(child);
        } while (FindNextFileW(h, &fd));
        FindClose(h);
    }
    RemoveDirectoryW(dir);
}

static bool add_plan_op(update_plan_t *plan, op_kind_t kind, const wchar_t *raw_rel) {
    wchar_t *norm = NULL;
    if (!validate_and_normalize_rel(raw_rel, &norm)) {
        return false;
    }
    if (plan->op_count == plan->op_cap) {
        size_t next_cap = plan->op_cap ? plan->op_cap * 2 : 64;
        plan_op_t *next = (plan_op_t *)realloc(plan->ops, next_cap * sizeof(plan_op_t));
        if (!next) {
            free(norm);
            return false;
        }
        plan->ops = next;
        plan->op_cap = next_cap;
    }
    plan->ops[plan->op_count].kind = kind;
    plan->ops[plan->op_count].rel = norm;
    plan->op_count++;
    return true;
}

static void free_plan(update_plan_t *p) {
    free(p->resources_dir);
    free(p->stage_dir);
    free(p->backup_dir);
    free(p->restart_exe);
    for (size_t i = 0; i < p->restart_arg_count; i++) free(p->restart_args[i]);
    free(p->log_file);
    free(p->status_file);
    for (size_t i = 0; i < p->op_count; i++) free(p->ops[i].rel);
    free(p->ops);
}

static bool parse_plan_file(const wchar_t *plan_path, update_plan_t *plan, char *err_buf, size_t err_cap) {
    HANDLE h = CreateFileW(plan_path, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    if (h == INVALID_HANDLE_VALUE) {
        snprintf(err_buf, err_cap, "failed to open plan file (err=%lu)", (unsigned long)GetLastError());
        return false;
    }
    LARGE_INTEGER sz;
    if (!GetFileSizeEx(h, &sz) || sz.QuadPart <= 0 || sz.QuadPart > 32 * 1024 * 1024) {
        CloseHandle(h);
        snprintf(err_buf, err_cap, "invalid plan file size");
        return false;
    }
    size_t buf_len = (size_t)sz.QuadPart;
    char *buf = (char *)malloc(buf_len + 1);
    if (!buf) {
        CloseHandle(h);
        snprintf(err_buf, err_cap, "out of memory reading plan");
        return false;
    }
    DWORD read_bytes = 0;
    BOOL ok = ReadFile(h, buf, (DWORD)buf_len, &read_bytes, NULL);
    CloseHandle(h);
    if (!ok || read_bytes != buf_len) {
        free(buf);
        snprintf(err_buf, err_cap, "failed to read complete plan file");
        return false;
    }
    if (memchr(buf, '\0', read_bytes) != NULL) {
        free(buf);
        snprintf(err_buf, err_cap, "plan file contains NUL byte");
        return false;
    }
    buf[read_bytes] = '\0';

    /* Strip UTF-8 BOM if present */
    char *cur = buf;
    if (read_bytes >= 3 && (unsigned char)cur[0] == 0xEF && (unsigned char)cur[1] == 0xBB && (unsigned char)cur[2] == 0xBF) {
        cur += 3;
    }

    size_t line_no = 0;
    while (*cur) {
        line_no++;
        char *eol = cur;
        while (*eol && *eol != '\n' && *eol != '\r') eol++;
        char saved = *eol;
        *eol = '\0';

        char *line = cur;
        while (*line == ' ' || *line == '\t') line++;
        if (*line != '\0' && *line != '#') {
            char *eq = strchr(line, '=');
            if (!eq) {
                snprintf(err_buf, err_cap, "malformed plan line %lu (missing '=')", (unsigned long)line_no);
                free(buf);
                return false;
            }
            *eq = '\0';
            const char *key = line;
            const char *val = eq + 1;

            if (strcmp(key, "VERSION") == 0) {
                plan->version = atoi(val);
            } else if (strcmp(key, "PID") == 0) {
                plan->pid = (DWORD)strtoul(val, NULL, 10);
            } else if (strcmp(key, "WAIT_TIMEOUT_MS") == 0) {
                unsigned long v = strtoul(val, NULL, 10);
                if (v > 0) {
                    if (v > MAX_WAIT_TIMEOUT_MS) v = MAX_WAIT_TIMEOUT_MS;
                    plan->wait_timeout_ms = (DWORD)v;
                }
            } else if (strcmp(key, "RETRY_ATTEMPTS") == 0) {
                unsigned long v = strtoul(val, NULL, 10);
                if (v > 0 && v <= 200) plan->retry_attempts = (DWORD)v;
            } else if (strcmp(key, "RETRY_DELAY_MS") == 0) {
                unsigned long v = strtoul(val, NULL, 10);
                if (v > 0 && v <= 5000) plan->retry_delay_ms = (DWORD)v;
            } else if (strcmp(key, "RESTART_ON_FAIL") == 0) {
                plan->restart_on_fail = (strcmp(val, "1") == 0 || strcmp(val, "true") == 0);
            } else if (strcmp(key, "CLEANUP_STAGE") == 0) {
                plan->cleanup_stage = !(strcmp(val, "0") == 0 || strcmp(val, "false") == 0);
            } else if (strcmp(key, "RESOURCES_DIR") == 0) {
                wchar_t *w = utf8_to_wide(val, -1);
                if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                free(plan->resources_dir);
                plan->resources_dir = w;
            } else if (strcmp(key, "STAGE_DIR") == 0) {
                wchar_t *w = utf8_to_wide(val, -1);
                if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                free(plan->stage_dir);
                plan->stage_dir = w;
            } else if (strcmp(key, "BACKUP_DIR") == 0) {
                wchar_t *w = utf8_to_wide(val, -1);
                if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                free(plan->backup_dir);
                plan->backup_dir = w;
            } else if (strcmp(key, "RESTART_EXE") == 0) {
                wchar_t *w = utf8_to_wide(val, -1);
                if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                free(plan->restart_exe);
                plan->restart_exe = w;
            } else if (strcmp(key, "RESTART_ARG") == 0) {
                if (plan->restart_arg_count < MAX_RESTART_ARGS) {
                    wchar_t *w = utf8_to_wide(val, -1);
                    if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                    plan->restart_args[plan->restart_arg_count++] = w;
                }
            } else if (strcmp(key, "LOG_FILE") == 0) {
                if (!plan->log_file) {
                    wchar_t *w = utf8_to_wide(val, -1);
                    if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                    plan->log_file = w;
                }
            } else if (strcmp(key, "STATUS_FILE") == 0) {
                wchar_t *w = utf8_to_wide(val, -1);
                if (!w) { snprintf(err_buf, err_cap, "invalid UTF-8 at line %lu", (unsigned long)line_no); free(buf); return false; }
                free(plan->status_file);
                plan->status_file = w;
            } else if (strcmp(key, "APPLY") == 0) {
                wchar_t *wval = utf8_to_wide(val, -1);
                bool added = wval && add_plan_op(plan, OP_APPLY, wval);
                free(wval);
                if (!added) {
                    snprintf(err_buf, err_cap, "invalid APPLY relative path at line %lu", (unsigned long)line_no);
                    free(buf);
                    return false;
                }
            } else if (strcmp(key, "REMOVE") == 0) {
                wchar_t *wval = utf8_to_wide(val, -1);
                bool added = wval && add_plan_op(plan, OP_REMOVE, wval);
                free(wval);
                if (!added) {
                    snprintf(err_buf, err_cap, "invalid REMOVE relative path at line %lu", (unsigned long)line_no);
                    free(buf);
                    return false;
                }
            } else {
                snprintf(err_buf, err_cap, "unknown plan key at line %lu", (unsigned long)line_no);
                free(buf);
                return false;
            }
        }

        if (saved == '\0') break;
        cur = eol + 1;
        if (saved == '\r' && *cur == '\n') cur++;
    }

    free(buf);

    if (plan->version != 1) {
        snprintf(err_buf, err_cap, "unsupported plan VERSION=%d", plan->version);
        return false;
    }

    wchar_t *canon_res = canonicalize_abs_dir(plan->resources_dir);
    wchar_t *canon_stage = canonicalize_abs_dir(plan->stage_dir);
    wchar_t *canon_bak = canonicalize_abs_dir(plan->backup_dir);
    if (!canon_res || !canon_stage || !canon_bak) {
        free(canon_res);
        free(canon_stage);
        free(canon_bak);
        snprintf(err_buf, err_cap, "RESOURCES_DIR / STAGE_DIR / BACKUP_DIR must be valid non-root absolute paths");
        return false;
    }
    if (dirs_overlap(canon_res, canon_stage) ||
        dirs_overlap(canon_res, canon_bak) ||
        dirs_overlap(canon_stage, canon_bak)) {
        free(canon_res);
        free(canon_stage);
        free(canon_bak);
        snprintf(err_buf, err_cap, "RESOURCES_DIR / STAGE_DIR / BACKUP_DIR must not overlap");
        return false;
    }
    free(plan->resources_dir);
    free(plan->stage_dir);
    free(plan->backup_dir);
    plan->resources_dir = canon_res;
    plan->stage_dir = canon_stage;
    plan->backup_dir = canon_bak;

    if (plan->op_count == 0) {
        snprintf(err_buf, err_cap, "plan contains zero APPLY/REMOVE operations");
        return false;
    }
    return true;
}

static bool wait_for_parent_exit(const update_plan_t *plan) {
    if (plan->pid == 0) return true;
    HANDLE hProc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, FALSE, plan->pid);
    if (!hProc) {
        hProc = OpenProcess(SYNCHRONIZE, FALSE, plan->pid);
    }
    if (!hProc) {
        DWORD err = GetLastError();
        if (err == ERROR_INVALID_PARAMETER) {
            log_msg("parent pid=%lu already exited", (unsigned long)plan->pid);
            return true;
        }
        log_msg("OpenProcess(pid=%lu) returned err=%lu; waiting 500ms grace", (unsigned long)plan->pid, (unsigned long)err);
        Sleep(500);
        return true;
    }

    /* Guard against PID reuse if restart_exe is known */
    if (plan->restart_exe && plan->restart_exe[0]) {
        wchar_t img_path[4096];
        DWORD img_len = (DWORD)(sizeof(img_path) / sizeof(img_path[0]));
        if (QueryFullProcessImageNameW(hProc, 0, img_path, &img_len)) {
            wchar_t canon_restart[4096];
            DWORD rlen = GetFullPathNameW(plan->restart_exe, (DWORD)(sizeof(canon_restart) / sizeof(canon_restart[0])), canon_restart, NULL);
            if (rlen > 0 && rlen < (sizeof(canon_restart) / sizeof(canon_restart[0])) && _wcsicmp(img_path, canon_restart) != 0) {
                log_msg("parent pid=%lu image differs from restart_exe (likely PID reused); proceeding", (unsigned long)plan->pid);
                CloseHandle(hProc);
                return true;
            }
        }
    }

    log_msg("waiting for parent pid=%lu (timeout=%lu ms)", (unsigned long)plan->pid, (unsigned long)plan->wait_timeout_ms);
    DWORD wr = WaitForSingleObject(hProc, plan->wait_timeout_ms);
    CloseHandle(hProc);
    if (wr == WAIT_OBJECT_0) {
        Sleep(250); /* allow Windows to release file mappings */
        log_msg("parent pid=%lu exited cleanly", (unsigned long)plan->pid);
        return true;
    }
    log_msg("wait for parent pid=%lu failed/timed out (wr=%lu)", (unsigned long)plan->pid, (unsigned long)wr);
    return false;
}

static bool append_quoted_arg(wchar_t **buf, size_t *len, size_t *cap, const wchar_t *arg) {
    if (!arg) return false;
    size_t need = *len + wcslen(arg) * 2 + 6;
    if (need > *cap) {
        size_t ncap = need * 2;
        wchar_t *nb = (wchar_t *)realloc(*buf, ncap * sizeof(wchar_t));
        if (!nb) return false;
        *buf = nb;
        *cap = ncap;
    }
    if (*len > 0) (*buf)[(*len)++] = L' ';
    (*buf)[(*len)++] = L'"';
    size_t backslashes = 0;
    for (const wchar_t *p = arg; *p; p++) {
        if (*p == L'\\') {
            backslashes++;
        } else if (*p == L'"') {
            for (size_t k = 0; k < backslashes * 2 + 1; k++) (*buf)[(*len)++] = L'\\';
            (*buf)[(*len)++] = L'"';
            backslashes = 0;
        } else {
            for (size_t k = 0; k < backslashes; k++) (*buf)[(*len)++] = L'\\';
            (*buf)[(*len)++] = *p;
            backslashes = 0;
        }
    }
    for (size_t k = 0; k < backslashes * 2; k++) (*buf)[(*len)++] = L'\\';
    (*buf)[(*len)++] = L'"';
    (*buf)[*len] = L'\0';
    return true;
}

static bool launch_restart_exe(const update_plan_t *plan) {
    if (!plan->restart_exe || !plan->restart_exe[0]) return true;
    if (!path_exists_file(plan->restart_exe)) {
        log_msg("restart exe missing, skipping relaunch");
        return false;
    }

    size_t cmd_len = 0, cmd_cap = 512;
    wchar_t *cmd = (wchar_t *)calloc(cmd_cap, sizeof(wchar_t));
    if (!cmd) return false;
    if (!append_quoted_arg(&cmd, &cmd_len, &cmd_cap, plan->restart_exe)) {
        free(cmd);
        return false;
    }
    for (size_t i = 0; i < plan->restart_arg_count; i++) {
        if (!append_quoted_arg(&cmd, &cmd_len, &cmd_cap, plan->restart_args[i])) {
            free(cmd);
            return false;
        }
    }

    wchar_t *cwd = wdup(plan->restart_exe);
    if (cwd) {
        for (wchar_t *p = cwd; *p; p++) {
            if (*p == L'/') *p = L'\\';
        }
        wchar_t *slash = wcsrchr(cwd, L'\\');
        if (slash) {
            if (slash == cwd + 2 && cwd[1] == L':') {
                slash[1] = L'\0'; /* preserve C:\ root */
            } else {
                *slash = L'\0';
            }
        } else {
            free(cwd);
            cwd = NULL;
        }
    }

    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    ZeroMemory(&si, sizeof(si));
    ZeroMemory(&pi, sizeof(pi));
    si.cb = sizeof(si);

    BOOL ok = CreateProcessW(
        plan->restart_exe,
        cmd,
        NULL,
        NULL,
        FALSE,
        DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
        NULL,
        cwd,
        &si,
        &pi
    );
    DWORD err = ok ? 0 : GetLastError();
    if (ok) {
        log_msg("relaunched app pid=%lu", (unsigned long)pi.dwProcessId);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    } else {
        log_msg("failed to relaunch app (err=%lu)", (unsigned long)err);
    }
    free(cmd);
    free(cwd);
    return ok ? true : false;
}

static wchar_t *make_backup_slot_path(const wchar_t *backup_dir, size_t op_index) {
    wchar_t slot[32];
    swprintf(slot, sizeof(slot) / sizeof(slot[0]), L"%06lu.bak", (unsigned long)op_index);
    return join_path(backup_dir, slot);
}

static bool rollback_ops(
    const update_plan_t *plan,
    const applied_op_t *done,
    size_t done_count
) {
    bool all_ok = true;
    log_msg("starting rollback of %lu applied operation(s)", (unsigned long)done_count);
    for (size_t idx = done_count; idx > 0; idx--) {
        const applied_op_t *a = &done[idx - 1];
        wchar_t *dst = join_path(plan->resources_dir, a->rel);
        char *rel_u8 = wide_to_utf8(a->rel);
        DWORD err = 0;

        if (dst) {
            if (a->backup_path) {
                if (!move_or_copy_replace(a->backup_path, dst, true, plan->retry_attempts, plan->retry_delay_ms, &err)) {
                    log_msg("rollback restore FAILED for %s (err=%lu)", rel_u8 ? rel_u8 : "?", (unsigned long)err);
                    all_ok = false;
                } else {
                    log_msg("rollback restored %s", rel_u8 ? rel_u8 : "?");
                }
            } else if (a->kind == OP_APPLY) {
                if (!delete_file_retry(dst, plan->retry_attempts, plan->retry_delay_ms, &err)) {
                    log_msg("rollback delete FAILED for new file %s (err=%lu)", rel_u8 ? rel_u8 : "?", (unsigned long)err);
                    all_ok = false;
                } else {
                    log_msg("rollback removed new file %s", rel_u8 ? rel_u8 : "?");
                }
            }
        } else {
            all_ok = false;
        }
        free(rel_u8);
        free(dst);
    }
    return all_ok;
}

int main(void) {
    int argc = 0;
    LPWSTR *argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (!argv) {
        fprintf(stderr, "CommandLineToArgvW failed\n");
        return 1;
    }

    const wchar_t *plan_path = NULL;
    const wchar_t *cli_log = NULL;
    DWORD cli_wait_ms = 0;

    for (int i = 1; i < argc; i++) {
        if (wcscmp(argv[i], L"--version") == 0 || wcscmp(argv[i], L"-v") == 0) {
            printf("ak-updater %s\n", AK_UPDATER_VERSION);
            LocalFree(argv);
            return 0;
        } else if (wcscmp(argv[i], L"--plan") == 0 && i + 1 < argc) {
            plan_path = argv[++i];
        } else if (wcscmp(argv[i], L"--log") == 0 && i + 1 < argc) {
            cli_log = argv[++i];
        } else if (wcscmp(argv[i], L"--wait-timeout-ms") == 0 && i + 1 < argc) {
            unsigned long v = wcstoul(argv[++i], NULL, 10);
            if (v > MAX_WAIT_TIMEOUT_MS) v = MAX_WAIT_TIMEOUT_MS;
            cli_wait_ms = (DWORD)v;
        } else if (wcscmp(argv[i], L"--help") == 0 || wcscmp(argv[i], L"-h") == 0) {
            printf("Usage: ak-updater.exe --version | --plan <file> [--log <file>] [--wait-timeout-ms <ms>]\n");
            LocalFree(argv);
            return 0;
        }
    }

    if (!plan_path || !plan_path[0]) {
        fprintf(stderr, "ak-updater: missing --plan <file>\n");
        LocalFree(argv);
        return 2;
    }

    update_plan_t plan;
    ZeroMemory(&plan, sizeof(plan));
    plan.wait_timeout_ms = DEFAULT_WAIT_TIMEOUT_MS;
    plan.retry_attempts = DEFAULT_RETRY_ATTEMPTS;
    plan.retry_delay_ms = DEFAULT_RETRY_DELAY_MS;
    plan.restart_on_fail = false;
    plan.cleanup_stage = true;
    if (cli_log) plan.log_file = wdup(cli_log);

    char err_buf[512] = {0};
    if (!parse_plan_file(plan_path, &plan, err_buf, sizeof(err_buf))) {
        if (plan.log_file) log_open(plan.log_file);
        log_msg("plan parse error: %s", err_buf);
        fprintf(stderr, "ak-updater: %s\n", err_buf);
        log_close();
        free_plan(&plan);
        LocalFree(argv);
        return 2;
    }
    if (cli_wait_ms > 0) plan.wait_timeout_ms = cli_wait_ms;

    if (plan.log_file) log_open(plan.log_file);
    log_msg("ak-updater %s started (ops=%lu, pid=%lu)", AK_UPDATER_VERSION, (unsigned long)plan.op_count, (unsigned long)plan.pid);

    /* Step 1: Wait for parent Electron app to exit */
    if (!wait_for_parent_exit(&plan)) {
        write_status_file(plan.status_file, "timeout", "parent process did not exit in time", 0, 0);
        log_close();
        free_plan(&plan);
        LocalFree(argv);
        return 3;
    }

    /* Step 2: Preflight check all staged APPLY files exist before touching target */
    for (size_t i = 0; i < plan.op_count; i++) {
        if (plan.ops[i].kind != OP_APPLY) continue;
        wchar_t *src = join_path(plan.stage_dir, plan.ops[i].rel);
        bool ok = src && path_exists_file(src);
        free(src);
        if (!ok) {
            char *rel_u8 = wide_to_utf8(plan.ops[i].rel);
            snprintf(err_buf, sizeof(err_buf), "staged file missing: %s", rel_u8 ? rel_u8 : "?");
            log_msg("preflight FAILED: %s", err_buf);
            free(rel_u8);
            write_status_file(plan.status_file, "preflight-failed", err_buf, 0, 0);
            if (plan.restart_on_fail) launch_restart_exe(&plan);
            log_close();
            free_plan(&plan);
            LocalFree(argv);
            return 4;
        }
    }

    /* Clean any stale backup dir from a previous attempt */
    delete_dir_recursive_best_effort(plan.backup_dir);

    /* Step 3: Transactional apply with unique per-op backup slots (preserving STAGE_DIR intact) */
    applied_op_t *done = (applied_op_t *)calloc(plan.op_count, sizeof(applied_op_t));
    if (!done) {
        log_msg("out of memory allocating applied op table");
        write_status_file(plan.status_file, "error", "out of memory", 0, 0);
        log_close();
        free_plan(&plan);
        LocalFree(argv);
        return 1;
    }

    size_t done_count = 0;
    size_t applied_count = 0;
    size_t removed_count = 0;
    bool failed = false;

    for (size_t i = 0; i < plan.op_count; i++) {
        const plan_op_t *op = &plan.ops[i];
        wchar_t *dst = join_path(plan.resources_dir, op->rel);
        wchar_t *bak = make_backup_slot_path(plan.backup_dir, i + 1);
        wchar_t *src = (op->kind == OP_APPLY) ? join_path(plan.stage_dir, op->rel) : NULL;
        char *rel_u8 = wide_to_utf8(op->rel);
        bool bak_owned_by_done = false;

        if (!dst || !bak || (op->kind == OP_APPLY && !src)) {
            snprintf(err_buf, sizeof(err_buf), "memory allocation failed for %s", rel_u8 ? rel_u8 : "?");
            failed = true;
        } else if (op->kind == OP_APPLY) {
            bool had_bak = false;
            DWORD err = 0;
            if (path_is_directory(dst)) {
                snprintf(err_buf, sizeof(err_buf), "target is a directory: %s", rel_u8 ? rel_u8 : "?");
                failed = true;
            } else if (path_exists_file(dst)) {
                if (!move_or_copy_replace(dst, bak, true, plan.retry_attempts, plan.retry_delay_ms, &err)) {
                    snprintf(err_buf, sizeof(err_buf), "backup failed for %s (err=%lu)", rel_u8 ? rel_u8 : "?", (unsigned long)err);
                    failed = true;
                } else {
                    had_bak = true;
                }
            }
            if (!failed) {
                if (!copy_atomic_replace(src, dst, plan.retry_attempts, plan.retry_delay_ms, &err)) {
                    snprintf(err_buf, sizeof(err_buf), "replace failed for %s (err=%lu)", rel_u8 ? rel_u8 : "?", (unsigned long)err);
                    if (had_bak) {
                        DWORD rerr = 0;
                        if (!move_or_copy_replace(bak, dst, true, plan.retry_attempts, plan.retry_delay_ms, &rerr)) {
                            log_msg("immediate restore FAILED for %s (err=%lu)", rel_u8 ? rel_u8 : "?", (unsigned long)rerr);
                        }
                    }
                    failed = true;
                } else {
                    done[done_count].kind = OP_APPLY;
                    done[done_count].rel = op->rel;
                    done[done_count].backup_path = had_bak ? bak : NULL;
                    bak_owned_by_done = had_bak;
                    done_count++;
                    applied_count++;
                }
            }
        } else { /* OP_REMOVE */
            if (path_exists_file(dst)) {
                DWORD err = 0;
                if (!move_or_copy_replace(dst, bak, true, plan.retry_attempts, plan.retry_delay_ms, &err)) {
                    snprintf(err_buf, sizeof(err_buf), "remove/backup failed for %s (err=%lu)", rel_u8 ? rel_u8 : "?", (unsigned long)err);
                    failed = true;
                } else {
                    done[done_count].kind = OP_REMOVE;
                    done[done_count].rel = op->rel;
                    done[done_count].backup_path = bak;
                    bak_owned_by_done = true;
                    done_count++;
                    removed_count++;
                }
            }
        }

        free(rel_u8);
        free(src);
        if (!bak_owned_by_done) free(bak);
        free(dst);

        if (failed) {
            log_msg("apply FAILED: %s", err_buf);
            break;
        }
    }

    if (failed) {
        bool rb_ok = rollback_ops(&plan, done, done_count);
        if (rb_ok) {
            delete_dir_recursive_best_effort(plan.backup_dir);
            write_status_file(plan.status_file, "rolled-back", err_buf, applied_count, removed_count);
        } else {
            log_msg("rollback was partial; preserving BACKUP_DIR for manual recovery");
            write_status_file(plan.status_file, "rollback-partial", err_buf, applied_count, removed_count);
        }
        if (plan.restart_on_fail) {
            launch_restart_exe(&plan);
        }
        for (size_t i = 0; i < done_count; i++) free(done[i].backup_path);
        free(done);
        log_close();
        free_plan(&plan);
        LocalFree(argv);
        return 1;
    }

    /* Step 4: Commit succeeded — clean backup & stage, record status, relaunch app */
    log_msg("apply SUCCEEDED (applied=%lu, removed=%lu)", (unsigned long)applied_count, (unsigned long)removed_count);
    delete_dir_recursive_best_effort(plan.backup_dir);
    if (plan.cleanup_stage) {
        delete_dir_recursive_best_effort(plan.stage_dir);
    }
    write_status_file(plan.status_file, "ok", "updated", applied_count, removed_count);
    launch_restart_exe(&plan);

    for (size_t i = 0; i < done_count; i++) free(done[i].backup_path);
    free(done);
    log_close();
    free_plan(&plan);
    LocalFree(argv);
    return 0;
}
