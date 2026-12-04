
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <bcrypt.h>

#include "bridge.h"
#include "llama.h"
#include "pinned_manifest.h"
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <fcntl.h>
#include <io.h>
#include <string>
#include <vector>

template <class T> T symbol(HMODULE module, const char *name) {
    auto address = GetProcAddress(module, name);
    if (!address)
        throw 1;
    return reinterpret_cast<T>(address);
}

struct Handles {
    std::vector<HANDLE> handles;
    ~Handles() {
        for (auto handle : handles)
            CloseHandle(handle);
    }
    HANDLE keep(HANDLE handle) {
        if (handle == INVALID_HANDLE_VALUE || !handle)
            throw 1;
        handles.push_back(handle);
        return handle;
    }
};
static std::wstring absolute(const wchar_t *path) {
    std::wstring value(path);
    if (value.size() < 3 || value[1] != L':' || value[2] != L'\\')
        throw 1;
    DWORD count = GetFullPathNameW(path, 0, nullptr, nullptr);
    if (!count)
        throw 1;
    std::wstring full(count, L'\0');
    if (!GetFullPathNameW(path, count, full.data(), nullptr))
        throw 1;
    full.resize(wcslen(full.c_str()));
    return full;
}
static void lock_directories(Handles &handles, const std::wstring &file) {
    for (size_t end = file.find(L'\\', 3); end != std::wstring::npos;
         end = file.find(L'\\', end + 1)) {
        auto part = file.substr(0, end);
        auto handle = handles.keep(CreateFileW(
            part.c_str(), FILE_READ_ATTRIBUTES, FILE_SHARE_READ | FILE_SHARE_WRITE, nullptr,
            OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
        BY_HANDLE_FILE_INFORMATION info{};
        if (!GetFileInformationByHandle(handle, &info) ||
            !(info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY) ||
            (info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT))
            throw 1;
    }
}
static HANDLE lock_file(Handles &handles, const std::wstring &file) {
    lock_directories(handles, file);
    auto handle = handles.keep(
        CreateFileW(file.c_str(), GENERIC_READ, FILE_SHARE_READ, nullptr, OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT, nullptr));
    BY_HANDLE_FILE_INFORMATION info{};
    if (!GetFileInformationByHandle(handle, &info) ||
        (info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)))
        throw 1;
    return handle;
}
static std::string sha256(HANDLE file) {
    // Load the hashing provider only from System32; do not create an app-local
    // bcrypt import before our identity checks can run.
    static HMODULE crypto = LoadLibraryExW(L"bcrypt.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!crypto)
        throw 1;
    auto BCryptOpenAlgorithmProvider =
        symbol<decltype(&::BCryptOpenAlgorithmProvider)>(crypto, "BCryptOpenAlgorithmProvider");
    auto BCryptCreateHash = symbol<decltype(&::BCryptCreateHash)>(crypto, "BCryptCreateHash");
    auto BCryptCloseAlgorithmProvider =
        symbol<decltype(&::BCryptCloseAlgorithmProvider)>(crypto, "BCryptCloseAlgorithmProvider");
    auto BCryptHashData = symbol<decltype(&::BCryptHashData)>(crypto, "BCryptHashData");
    auto BCryptFinishHash = symbol<decltype(&::BCryptFinishHash)>(crypto, "BCryptFinishHash");
    auto BCryptDestroyHash = symbol<decltype(&::BCryptDestroyHash)>(crypto, "BCryptDestroyHash");
    BCRYPT_ALG_HANDLE algorithm = nullptr;
    BCRYPT_HASH_HANDLE hash = nullptr;
    if (BCryptOpenAlgorithmProvider(&algorithm, BCRYPT_SHA256_ALGORITHM, nullptr, 0) < 0)
        throw 1;
    if (BCryptCreateHash(algorithm, &hash, nullptr, 0, nullptr, 0, 0) < 0) {
        BCryptCloseAlgorithmProvider(algorithm, 0);
        throw 1;
    }
    unsigned char data[65536], digest[32];
    DWORD n = 0;
    bool ok = true;
    do {
        if (!ReadFile(file, data, sizeof(data), &n, nullptr)) {
            ok = false;
            break;
        }
        if (n && BCryptHashData(hash, data, n, 0) < 0) {
            ok = false;
            break;
        }
    } while (n);
    if (ok)
        ok = BCryptFinishHash(hash, digest, sizeof(digest), 0) >= 0;
    BCryptDestroyHash(hash);
    BCryptCloseAlgorithmProvider(algorithm, 0);
    if (!ok)
        throw 1;
    const char *hex = "0123456789abcdef";
    std::string result;
    for (auto byte : digest) {
        result.push_back(hex[byte >> 4]);
        result.push_back(hex[byte & 15]);
    }
    return result;
}
static bool same_file(HANDLE first, HANDLE second) {
    BY_HANDLE_FILE_INFORMATION a{}, b{};
    return GetFileInformationByHandle(first, &a) && GetFileInformationByHandle(second, &b) &&
           a.dwVolumeSerialNumber == b.dwVolumeSerialNumber &&
           a.nFileIndexHigh == b.nFileIndexHigh && a.nFileIndexLow == b.nFileIndexLow;
}
static std::string utf8(const wchar_t *text) {
    int n =
        WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text, -1, nullptr, 0, nullptr, nullptr);
    if (!n)
        throw 1;
    std::string result(n, '\0');
    WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text, -1, result.data(), n, nullptr,
                        nullptr);
    result.pop_back();
    return result;
}
static void silence(ggml_log_level, const char *, void *) {}
static bool progress(float, void *) { return true; }
// This entry point is only for the isolated diagnostic child. The caller must
// establish its memory job and retain a duplicate of stdout before invoking it.
extern "C" uint32_t herd_draft_vocab_check(const uint16_t *server, const uint16_t *target_path_arg,
                                           const uint16_t *draft_path_arg) noexcept {
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
    _set_abort_behavior(0, _WRITE_ABORT_MSG | _CALL_REPORTFAULT);
    if (!server || !target_path_arg || !draft_path_arg)
        return 4;
    uint32_t stage = 4;
    try {
        Handles retained;
        // Suppress both CRT and direct Win32 library output. Rust returns the
        // fixed protocol on the OS handle it duplicated before this call.
        HANDLE sink =
            retained.keep(CreateFileW(L"NUL", GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE,
                                      nullptr, OPEN_EXISTING, 0, nullptr));
        if (!SetStdHandle(STD_OUTPUT_HANDLE, sink) || !SetStdHandle(STD_ERROR_HANDLE, sink))
            throw 1;
        FILE *discarded = nullptr;
        if (freopen_s(&discarded, "NUL", "w", stdout) || freopen_s(&discarded, "NUL", "w", stderr))
            throw 1;
        stage = 2;
        auto server_file = absolute(reinterpret_cast<const wchar_t *>(server));
        auto server_handle = lock_file(retained, server_file);
        if (sha256(server_handle) !=
            "00d50686815af38249d0218c91558fbd0e9093ac8c074bac86196907f4305e31")
            throw 1;
        auto folder = server_file.substr(0, server_file.find_last_of(L'\\'));
        std::vector<HANDLE> locked_libraries;
        for (const auto &library : PINNED_LIBRARIES) {
            if (GetModuleHandleW(library.name))
                throw 1;
            auto handle = lock_file(retained, folder + L"\\" + library.name);
            if (sha256(handle) != library.sha256)
                throw 1;
            locked_libraries.push_back(handle);
        }
        stage = 3;
        std::wstring target_file = absolute(reinterpret_cast<const wchar_t *>(target_path_arg)),
                     draft_file = absolute(reinterpret_cast<const wchar_t *>(draft_path_arg));
        lock_file(retained, target_file);
        lock_file(retained, draft_file);
        stage = 4;
        auto load = [&](const wchar_t *name) {
            std::wstring path = folder + L"\\" + name;
            HMODULE module = LoadLibraryExW(path.c_str(), nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32);
            if (!module)
                throw 1;
            return module;
        };
        HMODULE llama = nullptr, common = nullptr;
        for (size_t i = 0; i < sizeof(PINNED_LIBRARIES) / sizeof(PINNED_LIBRARIES[0]); ++i) {
            HMODULE module = load(PINNED_LIBRARIES[i].name);
            wchar_t loaded[32768];
            if (!GetModuleFileNameW(module, loaded, 32768))
                throw 1;
            auto loaded_handle = lock_file(retained, absolute(loaded));
            if (!same_file(locked_libraries[i], loaded_handle))
                throw 1;
            if (wcscmp(PINNED_LIBRARIES[i].name, L"llama.dll") == 0)
                llama = module;
            if (wcscmp(PINNED_LIBRARIES[i].name, L"llama-common.dll") == 0)
                common = module;
        }
        auto defaults =
            symbol<decltype(&llama_model_default_params)>(llama, "llama_model_default_params");
        auto load_model =
            symbol<decltype(&llama_model_load_from_file)>(llama, "llama_model_load_from_file");
        auto free_model = symbol<decltype(&llama_model_free)>(llama, "llama_model_free");
        auto log_set = symbol<decltype(&llama_log_set)>(llama, "llama_log_set");
        auto verbosity = symbol<void (*)(int)>(common, "?common_log_set_verbosity_thold@@YAXH@Z");
        auto compatible = symbol<bool (*)(const llama_model *, const llama_model *)>(
            common, "?common_speculative_are_compatible@@YA_NPEBUllama_model@@0@Z");
        log_set(silence, nullptr);
        verbosity(INT_MIN);
        ggml_backend_dev_t devices[] = {nullptr};
        auto params = defaults();
        params.devices = devices;
        params.n_gpu_layers = 0;
        params.main_gpu = -1;
        params.split_mode = LLAMA_SPLIT_MODE_NONE;
        params.load_mode = LLAMA_LOAD_MODE_NONE;
        params.vocab_only = true;
        params.check_tensors = false;
        params.use_extra_bufts = false;
        params.load_mtp = false;
        params.progress_callback = progress;
        params.progress_callback_user_data = nullptr;
        auto target_path = utf8(target_file.c_str());
        auto draft_path = utf8(draft_file.c_str());
        auto target = load_model(target_path.c_str(), params);
        if (!target)
            return 3;
        auto draft = load_model(draft_path.c_str(), params);
        if (!draft) {
            free_model(target);
            return 3;
        }
        bool match = compatible(target, draft);
        free_model(draft);
        free_model(target);
        return match ? 0 : 1;
    } catch (...) {
        return stage;
    }
}
