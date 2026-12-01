#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>
#include <sl.h>
#include <sl_dlss_g.h>
#include <sl_helpers.h>
#include <sl_security.h>
#include <algorithm>
#include <cstdio>
#include <cwchar>
#include <filesystem>
#include <mutex>

using Microsoft::WRL::ComPtr;

namespace {
constexpr char project_id[] = "e0052625-be2f-50e1-bbc1-f81833c9709b";
std::mutex owner;

template <typename Fn>
Fn* exported(HMODULE module, const char* name) {
    return reinterpret_cast<Fn*>(GetProcAddress(module, name));
}

void message(char* out, size_t size, const char* text) {
    if (size) std::snprintf(out, size, "%s", text);
}

// The NGX runtime is Authenticode-signed by NVIDIA. Streamline's extra
// nested-signature policy is specific to its sl.* interposer and plugins.
bool verify_ngx(const wchar_t* path) {
    GUID policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    WINTRUST_FILE_INFO file{};
    file.cbStruct = sizeof(file);
    file.pcwszFilePath = path;
    WINTRUST_DATA trust{};
    trust.cbStruct = sizeof(trust);
    trust.dwUIChoice = WTD_UI_NONE;
    trust.dwUnionChoice = WTD_CHOICE_FILE;
    trust.pFile = &file;
    trust.dwStateAction = WTD_STATEACTION_VERIFY;
    trust.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
    bool nvidia = false;
    if (WinVerifyTrust(nullptr, &policy, &trust) == ERROR_SUCCESS) {
        auto* data = WTHelperProvDataFromStateData(trust.hWVTStateData);
        const auto* signer = data ? WTHelperGetProvSignerFromChain(
            data, 0, FALSE, 0) : nullptr;
        if (signer && signer->csCertChain) {
            wchar_t name[128]{};
            CertGetNameStringW(signer->pasCertChain[0].pCert,
                               CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, nullptr, name, 128);
            nvidia = std::wcscmp(name, L"NVIDIA Corporation") == 0;
        }
    }
    trust.dwStateAction = WTD_STATEACTION_CLOSE;
    WinVerifyTrust(nullptr, &policy, &trust);
    return nvidia;
}

struct Streamline {
    HMODULE module = nullptr;
    PFun_slShutdown* shutdown = nullptr;
    bool initialized = false;

    ~Streamline() {
        if (initialized) shutdown();
        if (module) FreeLibrary(module);
    }

    const char* load(const wchar_t* plugins) {
        const std::filesystem::path root(plugins);
        if (!root.is_absolute()) return "Streamline plugin directory must be absolute";
        for (const auto* dll : {L"sl.interposer.dll", L"sl.common.dll", L"sl.dlss_g.dll",
                                L"sl.reflex.dll", L"sl.pcl.dll"}) {
            if (!sl::security::verifyEmbeddedSignature((root / dll).c_str()))
                return "Missing or invalid NVIDIA Streamline runtime signature";
        }
        if (!verify_ngx((root / L"nvngx_dlssg.dll").c_str()))
            return "NGX DLSS-G runtime is missing or fails NVIDIA Authenticode verification";
        module = LoadLibraryExW((root / L"sl.interposer.dll").c_str(), nullptr,
                                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        if (!module) return "Cannot load signed NVIDIA Streamline interposer";
        const auto init = exported<PFun_slInit>(module, "slInit");
        shutdown = exported<PFun_slShutdown>(module, "slShutdown");
        if (!init || !shutdown) return "Streamline initialization exports missing";
        const sl::Feature features[] = {sl::kFeatureDLSS_G, sl::kFeatureReflex, sl::kFeaturePCL};
        sl::Preferences preferences{};
        preferences.pathsToPlugins = &plugins;
        preferences.numPathsToPlugins = 1;
        preferences.featuresToLoad = features;
        preferences.numFeaturesToLoad = static_cast<uint32_t>(std::size(features));
        preferences.engine = sl::EngineType::eCustom;
        preferences.engineVersion = "0.1.0";
        preferences.projectId = project_id;
        preferences.renderAPI = sl::RenderAPI::eD3D12;
        preferences.flags = sl::PreferenceFlags::eDisableCLStateTracking |
                            sl::PreferenceFlags::eUseManualHooking |
                            sl::PreferenceFlags::eUseFrameBasedResourceTagging;
        preferences.logLevel = sl::LogLevel::eOff;
        const auto result = init(preferences, sl::kSDKVersion);
        initialized = result == sl::Result::eOk;
        return initialized ? nullptr : sl::getResultAsStr(result);
    }
};
} // namespace

extern "C" int aether_streamline_fg_probe(
    const wchar_t* plugins, ID3D12Device* device, uint32_t* counters, char* error, size_t error_size) {
    std::lock_guard<std::mutex> guard(owner);
    try {
        Streamline sl;
        if (const auto* failed = sl.load(plugins)) {
            message(error, error_size, failed);
            return -1;
        }
        const auto set_device = exported<PFun_slSetD3DDevice>(sl.module, "slSetD3DDevice");
        const auto supported = exported<PFun_slIsFeatureSupported>(sl.module, "slIsFeatureSupported");
        const auto requirements = exported<PFun_slGetFeatureRequirements>(sl.module, "slGetFeatureRequirements");
        const auto version = exported<PFun_slGetFeatureVersion>(sl.module, "slGetFeatureVersion");
        if (!set_device || !supported || !requirements || !version) {
            message(error, error_size, "Streamline capability exports missing");
            return -1;
        }
        const auto attached = set_device(device);
        if (attached != sl::Result::eOk) {
            message(error, error_size, sl::getResultAsStr(attached));
            return -1;
        }
        auto luid = device->GetAdapterLuid();
        sl::AdapterInfo adapter{};
        adapter.deviceLUID = reinterpret_cast<uint8_t*>(&luid);
        adapter.deviceLUIDSizeInBytes = sizeof(luid);
        sl::FeatureRequirements req{};
        const auto status = supported(sl::kFeatureDLSS_G, adapter);
        if (requirements(sl::kFeatureDLSS_G, req) == sl::Result::eOk)
            counters[0] = static_cast<uint32_t>(req.flags);
        sl::FeatureVersion versions{};
        if (version(sl::kFeatureDLSS_G, versions) == sl::Result::eOk) {
            counters[1] = versions.versionSL.major;
            counters[2] = versions.versionSL.minor;
            counters[3] = versions.versionSL.build;
        }
        counters[4] = static_cast<uint32_t>(status);
        message(error, error_size, sl::getResultAsStr(status));
        return 0;
    } catch (const std::exception& e) {
        message(error, error_size, e.what());
        return -1;
    }
}
