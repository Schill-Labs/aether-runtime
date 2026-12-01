#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>
#include <sl.h>
#include <sl_dlss_g.h>
#include <sl_helpers.h>
#include <sl_pcl.h>
#include <sl_reflex.h>
#include <sl_security.h>
#include <algorithm>
#include <cstdio>
#include <cwchar>
#include <filesystem>
#include <memory>
#include <mutex>
#include <stdexcept>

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
        if (GetEnvironmentVariableW(L"AETHER_STREAMLINE_LOG", nullptr, 0)) {
            preferences.logLevel = sl::LogLevel::eVerbose;
            preferences.logMessageCallback = [](sl::LogType, const char* line) {
                std::fputs(line, stderr);
            };
        }
        const auto result = init(preferences, sl::kSDKVersion);
        initialized = result == sl::Result::eOk;
        return initialized ? nullptr : sl::getResultAsStr(result);
    }
};
} // namespace

extern "C" int aether_streamline_fg_probe(
    const wchar_t* plugins, ID3D12Device* device, uint32_t* counters, char* error, size_t error_size) {
    std::unique_lock<std::mutex> guard(owner, std::try_to_lock);
    if (!guard.owns_lock()) {
        message(error, error_size, "Streamline is already in use");
        return -1;
    }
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

namespace {
constexpr uint32_t buffer_count = 3;
constexpr auto color_format = DXGI_FORMAT_R8G8B8A8_UNORM;
constexpr auto shader_resource = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE |
                                 D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

struct FrameConstants {
    float projection[16], inverse_projection[16], clip_to_previous[16], previous_to_clip[16];
    float camera[3], up[3], right[3], forward[3];
    float near_plane, far_plane, fov, aspect, jitter[2];
    uint32_t reset;
};

sl::float4x4 matrix(const float* values) {
    sl::float4x4 result;
    for (uint32_t row = 0; row < 4; ++row) {
        const auto* p = values + row * 4;
        result.setRow(row, {p[0], p[1], p[2], p[3]});
    }
    return result;
}

sl::float3 vector(const float* p) { return {p[0], p[1], p[2]}; }

void check(sl::Result result, const char* operation) {
    if (result != sl::Result::eOk)
        throw std::runtime_error(std::string(operation) + ": " + sl::getResultAsStr(result));
}

void check(HRESULT result, const char* operation) {
    if (FAILED(result)) {
        char code[32];
        std::snprintf(code, sizeof(code), " (0x%08lX)", static_cast<unsigned long>(result));
        throw std::runtime_error(std::string(operation) + code);
    }
}

template <typename Fn>
Fn* require_export(const Streamline& sl, const char* name) {
    auto* result = exported<Fn>(sl.module, name);
    if (!result) throw std::runtime_error(std::string("Missing Streamline export ") + name);
    return result;
}

template <typename Fn>
Fn* feature(const Streamline& sl, sl::Feature id, const char* name) {
    void* fn = nullptr;
    check(require_export<PFun_slGetFeatureFunction>(sl, "slGetFeatureFunction")(id, name, fn), name);
    if (!fn) throw std::runtime_error(name);
    return reinterpret_cast<Fn*>(fn);
}

template <typename Interface>
void upgrade(PFun_slUpgradeInterface* function, ComPtr<Interface>& native) {
    void* ownership = native.Detach();
    const auto status = function(&ownership);
    native.Attach(static_cast<Interface*>(ownership));
    check(status, "slUpgradeInterface");
}

struct Presenter {
    // Release native resources and proxies before unloading Streamline.
    std::unique_lock<std::mutex> ownership{owner, std::try_to_lock};
    Streamline streamline;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<IDXGISwapChain3> swapchain;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> command_list;
    ComPtr<ID3D12Fence> fence;
    uint64_t fence_value = 0;
    HANDLE event = nullptr;
    PFun_slGetNewFrameToken* new_token = nullptr;
    PFun_slSetConstants* set_constants = nullptr;
    PFun_slSetTagForFrame* set_tags = nullptr;
    PFun_slDLSSGSetOptions* set_options = nullptr;
    PFun_slDLSSGGetState* get_state = nullptr;
    PFun_slReflexSleep* sleep = nullptr;
    PFun_slPCLSetMarker* mark = nullptr;
    sl::FrameToken* token = nullptr;
    bool render_started = false;
    sl::ViewportHandle viewport{0u};
    uint32_t width = 0, height = 0;

    ~Presenter() {
        if (set_options && swapchain) {
            sl::DLSSGOptions options{};
            options.mode = sl::DLSSGMode::eOff;
            set_options(viewport, options);
        }
        if (event) CloseHandle(event);
    }

    void open(const wchar_t* plugins, ID3D12Device* native_device, HWND window,
              uint32_t w, uint32_t h) {
        if (!ownership.owns_lock()) throw std::runtime_error("Streamline is already in use");
        if (const auto* err = streamline.load(plugins)) throw std::runtime_error(err);
        check(require_export<PFun_slSetD3DDevice>(streamline, "slSetD3DDevice")(native_device),
              "slSetD3DDevice");
        auto luid = native_device->GetAdapterLuid();
        sl::AdapterInfo adapter{};
        adapter.deviceLUID = reinterpret_cast<uint8_t*>(&luid);
        adapter.deviceLUIDSizeInBytes = sizeof(luid);
        check(require_export<PFun_slIsFeatureSupported>(streamline, "slIsFeatureSupported")(
                  sl::kFeatureDLSS_G, adapter), "DLSS-G support");

        new_token = require_export<PFun_slGetNewFrameToken>(streamline, "slGetNewFrameToken");
        set_constants = require_export<PFun_slSetConstants>(streamline, "slSetConstants");
        set_tags = require_export<PFun_slSetTagForFrame>(streamline, "slSetTagForFrame");
        set_options = feature<PFun_slDLSSGSetOptions>(streamline, sl::kFeatureDLSS_G, "slDLSSGSetOptions");
        get_state = feature<PFun_slDLSSGGetState>(streamline, sl::kFeatureDLSS_G, "slDLSSGGetState");
        sleep = feature<PFun_slReflexSleep>(streamline, sl::kFeatureReflex, "slReflexSleep");
        mark = feature<PFun_slPCLSetMarker>(streamline, sl::kFeaturePCL, "slPCLSetMarker");
        auto* reflex_options = feature<PFun_slReflexSetOptions>(
            streamline, sl::kFeatureReflex, "slReflexSetOptions");
        sl::ReflexOptions reflex{};
        reflex.mode = sl::ReflexMode::eLowLatency;
        reflex.frameLimitUs = 33333;
        check(reflex_options(reflex), "slReflexSetOptions");

        sl::DLSSGState state{};
        check(get_state(viewport, state, nullptr), "slDLSSGGetState");
        if (w < state.minWidthOrHeight || h < state.minWidthOrHeight)
            throw std::runtime_error("Window is smaller than the DLSS-G minimum resolution");

        const auto* upgrade_interface =
            require_export<PFun_slUpgradeInterface>(streamline, "slUpgradeInterface");
        ComPtr<ID3D12Device> device(native_device);
        upgrade(upgrade_interface, device);
        D3D12_COMMAND_QUEUE_DESC queue_desc{};
        queue_desc.Type = D3D12_COMMAND_LIST_TYPE_DIRECT;
        check(device->CreateCommandQueue(&queue_desc, IID_PPV_ARGS(&queue)), "Create presentation queue");

        ComPtr<IDXGIFactory5> factory;
        check(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)), "CreateDXGIFactory2");
        upgrade(upgrade_interface, factory);
        DXGI_SWAP_CHAIN_DESC1 desc{};
        desc.Width = width = w;
        desc.Height = height = h;
        desc.Format = color_format;
        desc.SampleDesc.Count = 1;
        desc.BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT;
        desc.BufferCount = buffer_count;
        desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_DISCARD;
        desc.Scaling = DXGI_SCALING_STRETCH;
        desc.AlphaMode = DXGI_ALPHA_MODE_IGNORE;
        ComPtr<IDXGISwapChain1> created;
        check(factory->CreateSwapChainForHwnd(queue.Get(), window, &desc, nullptr, nullptr, &created),
              "Create Streamline swap chain");
        check(created.As(&swapchain), "Query Streamline presentation interface");
        ComPtr<IDXGISwapChain3> native_swapchain;
        check(require_export<PFun_slGetNativeInterface>(streamline, "slGetNativeInterface")(
                  swapchain.Get(), reinterpret_cast<void**>(native_swapchain.GetAddressOf())),
              "Validate Streamline swap chain");
        if (!native_swapchain || native_swapchain.Get() == swapchain.Get())
            throw std::runtime_error("Streamline did not intercept the swap chain");
        check(factory->MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER), "Disable Alt+Enter");

        check(native_device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT,
                                                     IID_PPV_ARGS(&allocator)), "Create copy allocator");
        check(native_device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.Get(),
                                               nullptr, IID_PPV_ARGS(&command_list)), "Create copy list");
        check(command_list->Close(), "Close initial copy list");
        check(native_device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)), "Create copy fence");
        event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        if (!event) throw std::runtime_error("Create copy fence event failed");

        sl::DLSSGOptions options{};
        options.mode = sl::DLSSGMode::eOn;
        options.numFramesToGenerate = 1;
        options.numBackBuffers = buffer_count;
        options.mvecDepthWidth = options.colorWidth = width;
        options.mvecDepthHeight = options.colorHeight = height;
        check(set_options(viewport, options), "slDLSSGSetOptions");
    }

    void begin(uint32_t index) {
        if (token) throw std::runtime_error("Previous frame was not presented");
        check(new_token(token, &index), "slGetNewFrameToken");
        check(sleep(*token), "slReflexSleep");
        check(mark(sl::PCLMarker::eSimulationStart, *token), "Simulation start");
    }

    void render_start() {
        if (!token || render_started) throw std::runtime_error("Invalid render start");
        render_started = true;
        check(mark(sl::PCLMarker::eSimulationEnd, *token), "Simulation end");
        check(mark(sl::PCLMarker::eRenderSubmitStart, *token), "Render submit start");
    }

    void wait(ID3D12Fence* source, uint64_t value) {
        if (!value) return;
        if (!source) throw std::runtime_error("Streamline omitted its input-processing fence");
        if (source->GetCompletedValue() >= value) return;
        check(source->SetEventOnCompletion(value, event), "Wait for frame fence");
        if (WaitForSingleObject(event, 5000) != WAIT_OBJECT_0)
            throw std::runtime_error("Timed out waiting for a presentation frame fence");
    }

    void present(ID3D12Resource* color, ID3D12Resource* depth, ID3D12Resource* motion,
                 const FrameConstants& frame, uint32_t* receipt) {
        if (!token || !render_started) throw std::runtime_error("DLSS-G frame did not begin");
        sl::Constants constants{};
        constants.cameraViewToClip = matrix(frame.projection);
        constants.clipToCameraView = matrix(frame.inverse_projection);
        constants.clipToPrevClip = matrix(frame.clip_to_previous);
        constants.prevClipToClip = matrix(frame.previous_to_clip);
        constants.jitterOffset = {frame.jitter[0], frame.jitter[1]};
        constants.mvecScale = {1.f / width, 1.f / height};
        constants.cameraPinholeOffset = {0, 0};
        constants.cameraPos = vector(frame.camera);
        constants.cameraUp = vector(frame.up);
        constants.cameraRight = vector(frame.right);
        constants.cameraFwd = vector(frame.forward);
        constants.cameraNear = frame.near_plane;
        constants.cameraFar = frame.far_plane;
        constants.cameraFOV = frame.fov;
        constants.cameraAspectRatio = frame.aspect;
        constants.depthInverted = sl::eFalse;
        constants.cameraMotionIncluded = sl::eTrue;
        constants.motionVectors3D = sl::eFalse;
        constants.reset = frame.reset ? sl::eTrue : sl::eFalse;
        check(set_constants(constants, *token, viewport), "slSetConstants");

        ComPtr<ID3D12Resource> target;
        check(swapchain->GetBuffer(swapchain->GetCurrentBackBufferIndex(), IID_PPV_ARGS(&target)),
              "Get Streamline back buffer");
        check(allocator->Reset(), "Reset copy allocator");
        check(command_list->Reset(allocator.Get(), nullptr), "Reset copy list");

        sl::Resource resources[] = {
            {sl::ResourceType::eTex2d, color, D3D12_RESOURCE_STATE_COPY_SOURCE},
            {sl::ResourceType::eTex2d, depth, shader_resource},
            {sl::ResourceType::eTex2d, motion, shader_resource},
        };
        const sl::ResourceTag tags[] = {
            {&resources[0], sl::kBufferTypeHUDLessColor, sl::eValidUntilPresent},
            {&resources[1], sl::kBufferTypeDepth, sl::eValidUntilPresent},
            {&resources[2], sl::kBufferTypeMotionVectors, sl::eValidUntilPresent},
        };
        check(set_tags(*token, viewport, tags, static_cast<uint32_t>(std::size(tags)), nullptr),
              "slSetTagForFrame");

        D3D12_RESOURCE_BARRIER barrier{};
        barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
        barrier.Transition = {target.Get(), D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                              D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST};
        command_list->ResourceBarrier(1, &barrier);
        command_list->CopyResource(target.Get(), color);
        std::swap(barrier.Transition.StateBefore, barrier.Transition.StateAfter);
        command_list->ResourceBarrier(1, &barrier);
        check(command_list->Close(), "Close copy list");
        ID3D12CommandList* lists[] = {command_list.Get()};
        queue->ExecuteCommandLists(1, lists);
        check(queue->Signal(fence.Get(), ++fence_value), "Signal frame copy");
        wait(fence.Get(), fence_value);
        check(mark(sl::PCLMarker::eRenderSubmitEnd, *token), "Render submit end");
        check(mark(sl::PCLMarker::ePresentStart, *token), "Present start");
        const auto presentation = swapchain->Present(0, 0);
        check(mark(sl::PCLMarker::ePresentEnd, *token), "Present end");
        check(presentation, "Present Streamline frame");
        sl::DLSSGState state{};
        check(get_state(viewport, state, nullptr), "slDLSSGGetState after Present");
        // Source writes happen on wgpu's different queue between calls.
        wait(static_cast<ID3D12Fence*>(state.inputsProcessingCompletionFence),
             state.lastPresentInputsProcessingCompletionFenceValue);
        token = nullptr;
        render_started = false;
        receipt[0] = static_cast<uint32_t>(state.status);
        receipt[1] = state.numFramesActuallyPresented;
        receipt[2] = static_cast<uint32_t>(presentation);
    }
};
} // namespace

extern "C" Presenter* aether_streamline_fg_open(
    const wchar_t* plugins, ID3D12Device* device, HWND window, uint32_t width, uint32_t height,
    char* error, size_t size) {
    try {
        auto result = std::make_unique<Presenter>();
        result->open(plugins, device, window, width, height);
        return result.release();
    } catch (const std::exception& e) {
        message(error, size, e.what());
        return nullptr;
    }
}

extern "C" int aether_streamline_fg_mark(
    Presenter* state, uint32_t start, uint32_t index, char* error, size_t size) {
    try {
        if (start) state->begin(index);
        else state->render_start();
        return 0;
    } catch (const std::exception& e) {
        message(error, size, e.what());
        return -1;
    }
}

extern "C" int aether_streamline_fg_present(
    Presenter* state, ID3D12Resource* color, ID3D12Resource* depth, ID3D12Resource* motion,
    const FrameConstants* frame, uint32_t* receipt, char* error, size_t size) {
    try {
        state->present(color, depth, motion, *frame, receipt);
        return 0;
    } catch (const std::exception& e) {
        message(error, size, e.what());
        return -1;
    }
}

extern "C" void aether_streamline_fg_close(Presenter* state) { delete state; }
