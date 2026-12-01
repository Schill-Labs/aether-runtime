#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>
#include <xess_fg/xefg_swapchain_d3d12.h>
#include <xell/xell_d3d12.h>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>

using Microsoft::WRL::ComPtr;

namespace {
constexpr uint32_t buffer_count = 3;
constexpr auto color_format = DXGI_FORMAT_R8G8B8A8_UNORM;
constexpr auto shader_resource = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE |
                                 D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;
std::mutex owner;

template <typename Fn>
Fn* exported(HMODULE module, const char* name) {
    return reinterpret_cast<Fn*>(GetProcAddress(module, name));
}

void message(char* out, size_t size, const char* text) {
    if (size) std::snprintf(out, size, "%s", text);
}

void check_hr(HRESULT result, const char* operation) {
    if (FAILED(result)) {
        char code[32];
        std::snprintf(code, sizeof(code), " (0x%08lX)", static_cast<unsigned long>(result));
        throw std::runtime_error(std::string(operation) + code);
    }
}

void check_xefg(xefg_swapchain_result_t result, const char* operation) {
    if (result != XEFG_SWAPCHAIN_RESULT_SUCCESS && result < 0) {
        char code[32];
        std::snprintf(code, sizeof(code), " (%d)", static_cast<int>(result));
        throw std::runtime_error(std::string(operation) + code);
    }
}

struct FrameConstants {
    float view[16];
    float projection[16];
    float jitter[2];
    float mv_scale[2];
    uint32_t reset;
    float frame_time_ms;
};

struct XefgApi {
    HMODULE xefg_mod = nullptr;
    HMODULE xell_mod = nullptr;

    decltype(&xefgSwapChainGetVersion) get_version = nullptr;
    decltype(&xefgSwapChainD3D12CreateContext) create_context = nullptr;
    decltype(&xefgSwapChainGetProperties) get_properties = nullptr;
    decltype(&xefgSwapChainD3D12InitFromSwapChainDesc) init_from_desc = nullptr;
    decltype(&xefgSwapChainD3D12GetSwapChainPtr) get_swapchain = nullptr;
    decltype(&xefgSwapChainTagFrameConstants) tag_constants = nullptr;
    decltype(&xefgSwapChainD3D12TagFrameResource) tag_resource = nullptr;
    decltype(&xefgSwapChainSetEnabled) set_enabled = nullptr;
    decltype(&xefgSwapChainSetPresentId) set_present_id = nullptr;
    decltype(&xefgSwapChainGetLastPresentStatus) get_last_status = nullptr;
    decltype(&xefgSwapChainSetLatencyReduction) set_latency = nullptr;
    decltype(&xefgSwapChainSetLoggingCallback) set_logging = nullptr;
    decltype(&xefgSwapChainDestroy) destroy = nullptr;

    decltype(&xellD3D12CreateContext) xell_create = nullptr;
    decltype(&xellDestroyContext) xell_destroy = nullptr;
    decltype(&xellSetSleepMode) xell_set_sleep = nullptr;
    decltype(&xellSleep) xell_sleep = nullptr;
    decltype(&xellAddMarkerData) xell_marker = nullptr;

    ~XefgApi() {
        if (xefg_mod) FreeLibrary(xefg_mod);
        if (xell_mod) FreeLibrary(xell_mod);
    }

    void load(const wchar_t* bin_dir) {
        const std::filesystem::path root(bin_dir);
        if (!root.is_absolute()) throw std::runtime_error("XeFG directory must be absolute");
        const auto fg_path = root / L"libxess_fg.dll";
        xefg_mod = LoadLibraryExW(fg_path.c_str(), nullptr,
                                  LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        if (!xefg_mod) throw std::runtime_error("Cannot load libxess_fg.dll");

        get_version = exported<decltype(xefgSwapChainGetVersion)>(xefg_mod, "xefgSwapChainGetVersion");
        create_context = exported<decltype(xefgSwapChainD3D12CreateContext)>(xefg_mod, "xefgSwapChainD3D12CreateContext");
        get_properties = exported<decltype(xefgSwapChainGetProperties)>(xefg_mod, "xefgSwapChainGetProperties");
        init_from_desc = exported<decltype(xefgSwapChainD3D12InitFromSwapChainDesc)>(xefg_mod, "xefgSwapChainD3D12InitFromSwapChainDesc");
        get_swapchain = exported<decltype(xefgSwapChainD3D12GetSwapChainPtr)>(xefg_mod, "xefgSwapChainD3D12GetSwapChainPtr");
        tag_constants = exported<decltype(xefgSwapChainTagFrameConstants)>(xefg_mod, "xefgSwapChainTagFrameConstants");
        tag_resource = exported<decltype(xefgSwapChainD3D12TagFrameResource)>(xefg_mod, "xefgSwapChainD3D12TagFrameResource");
        set_enabled = exported<decltype(xefgSwapChainSetEnabled)>(xefg_mod, "xefgSwapChainSetEnabled");
        set_present_id = exported<decltype(xefgSwapChainSetPresentId)>(xefg_mod, "xefgSwapChainSetPresentId");
        get_last_status = exported<decltype(xefgSwapChainGetLastPresentStatus)>(xefg_mod, "xefgSwapChainGetLastPresentStatus");
        set_latency = exported<decltype(xefgSwapChainSetLatencyReduction)>(xefg_mod, "xefgSwapChainSetLatencyReduction");
        set_logging = exported<decltype(xefgSwapChainSetLoggingCallback)>(xefg_mod, "xefgSwapChainSetLoggingCallback");
        destroy = exported<decltype(xefgSwapChainDestroy)>(xefg_mod, "xefgSwapChainDestroy");
        if (!get_version || !create_context || !get_properties || !init_from_desc || !get_swapchain ||
            !tag_constants || !tag_resource || !set_enabled || !set_present_id || !get_last_status ||
            !destroy) {
            throw std::runtime_error("Required libxess_fg.dll exports are missing");
        }

        const auto ll_path = root / L"libxell.dll";
        xell_mod = LoadLibraryExW(ll_path.c_str(), nullptr,
                                  LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS);
        if (xell_mod) {
            xell_create = exported<decltype(xellD3D12CreateContext)>(xell_mod, "xellD3D12CreateContext");
            xell_destroy = exported<decltype(xellDestroyContext)>(xell_mod, "xellDestroyContext");
            xell_set_sleep = exported<decltype(xellSetSleepMode)>(xell_mod, "xellSetSleepMode");
            xell_sleep = exported<decltype(xellSleep)>(xell_mod, "xellSleep");
            xell_marker = exported<decltype(xellAddMarkerData)>(xell_mod, "xellAddMarkerData");
        }
    }
};

struct Presenter {
    std::unique_lock<std::mutex> ownership{owner, std::try_to_lock};
    XefgApi api;
    xefg_swapchain_handle_t ctx = nullptr;
    xell_context_handle_t xell = nullptr;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<IDXGISwapChain3> swapchain;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> command_list;
    ComPtr<ID3D12Fence> fence;
    uint64_t fence_value = 0;
    HANDLE event = nullptr;
    uint32_t width = 0, height = 0;
    uint32_t current_present_id = 0;
    uint32_t max_interpolations = 0;

    ~Presenter() {
        if (queue && fence && event) {
            if (SUCCEEDED(queue->Signal(fence.Get(), ++fence_value))) {
                if (fence->GetCompletedValue() < fence_value) {
                    fence->SetEventOnCompletion(fence_value, event);
                    WaitForSingleObject(event, 2000);
                }
            }
        }
        if (ctx && api.set_enabled) {
            api.set_enabled(ctx, 0);
        }
        swapchain.Reset();
        if (ctx && api.destroy) {
            api.destroy(ctx);
            ctx = nullptr;
        }
        if (xell && api.xell_destroy) {
            api.xell_destroy(xell);
            xell = nullptr;
        }
        if (event) CloseHandle(event);
    }

    void open(const wchar_t* bin_dir, ID3D12Device* native_device, HWND window,
              uint32_t w, uint32_t h) {
        if (!ownership.owns_lock()) throw std::runtime_error("XeFG is already in use");
        api.load(bin_dir);
        check_xefg(api.create_context(native_device, &ctx), "xefgSwapChainD3D12CreateContext");
        if (api.set_logging && GetEnvironmentVariableW(L"AETHER_XEFG_LOG", nullptr, 0)) {
            api.set_logging(ctx, XEFG_SWAPCHAIN_LOGGING_LEVEL_DEBUG,
                [](const char* msg, xefg_swapchain_logging_level_t level, void*) {
                    std::fprintf(stderr, "[xefg %d] %s\n", static_cast<int>(level), msg);
                }, nullptr);
        }

        xefg_swapchain_properties_t props{};
        check_xefg(api.get_properties(ctx, &props), "xefgSwapChainGetProperties");
        max_interpolations = props.maxSupportedInterpolations;
        if (max_interpolations == 0) {
            throw std::runtime_error("XeFG reports zero supported interpolations on this adapter");
        }

        if (api.xell_create && api.xell_set_sleep && api.set_latency) {
            if (api.xell_create(native_device, &xell) == XELL_RESULT_SUCCESS && xell) {
                xell_sleep_params_t sleep_params{};
                sleep_params.minimumIntervalUs = 0;
                sleep_params.bLowLatencyMode = 1;
                sleep_params.bLowLatencyBoost = 0;
                api.xell_set_sleep(xell, &sleep_params);
                api.set_latency(ctx, xell);
            }
        }

        D3D12_COMMAND_QUEUE_DESC queue_desc{};
        queue_desc.Type = D3D12_COMMAND_LIST_TYPE_DIRECT;
        check_hr(native_device->CreateCommandQueue(&queue_desc, IID_PPV_ARGS(&queue)),
                 "Create XeFG presentation queue");

        ComPtr<IDXGIFactory4> factory;
        check_hr(CreateDXGIFactory2(0, IID_PPV_ARGS(&factory)), "CreateDXGIFactory2");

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

        xefg_swapchain_d3d12_init_params_t init{};
        init.pApplicationSwapChain = nullptr;
        init.initFlags = XEFG_SWAPCHAIN_INIT_FLAG_NONE;
        init.maxInterpolatedFrames = 1;
        init.uiMode = XEFG_SWAPCHAIN_UI_MODE_NONE;

        check_xefg(api.init_from_desc(ctx, window, &desc, nullptr, queue.Get(), factory.Get(), &init),
                   "xefgSwapChainD3D12InitFromSwapChainDesc");
        check_xefg(api.get_swapchain(ctx, IID_PPV_ARGS(&swapchain)), "xefgSwapChainD3D12GetSwapChainPtr");
        check_hr(factory->MakeWindowAssociation(window, DXGI_MWA_NO_ALT_ENTER), "Disable Alt+Enter");
        check_xefg(api.set_enabled(ctx, 1), "xefgSwapChainSetEnabled");

        check_hr(native_device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT,
                                                       IID_PPV_ARGS(&allocator)), "Create copy allocator");
        check_hr(native_device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, allocator.Get(),
                                                  nullptr, IID_PPV_ARGS(&command_list)), "Create copy list");
        check_hr(command_list->Close(), "Close initial copy list");
        check_hr(native_device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fence)), "Create copy fence");
        event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
        if (!event) throw std::runtime_error("Create copy fence event failed");
    }

    void wait_fence(uint64_t target) {
        if (fence->GetCompletedValue() >= target) return;
        check_hr(fence->SetEventOnCompletion(target, event), "SetEventOnCompletion");
        if (WaitForSingleObject(event, 5000) != WAIT_OBJECT_0)
            throw std::runtime_error("Timed out waiting for XeFG copy fence");
    }

    void begin_frame(uint32_t index) {
        current_present_id = index + 1;
        if (xell && api.xell_sleep && api.xell_marker) {
            api.xell_sleep(xell, current_present_id);
            api.xell_marker(xell, current_present_id, XELL_SIMULATION_START);
        }
    }

    void begin_render() {
        if (xell && api.xell_marker && current_present_id > 0) {
            api.xell_marker(xell, current_present_id, XELL_SIMULATION_END);
            api.xell_marker(xell, current_present_id, XELL_RENDERSUBMIT_START);
        }
    }

    void present(ID3D12Resource* color, ID3D12Resource* depth, ID3D12Resource* motion,
                 const FrameConstants& frame, int32_t* receipt) {
        if (current_present_id == 0) throw std::runtime_error("XeFG frame did not begin");
        xefg_swapchain_frame_constant_data_t constants{};
        std::memcpy(constants.viewMatrix, frame.view, sizeof(constants.viewMatrix));
        std::memcpy(constants.projectionMatrix, frame.projection, sizeof(constants.projectionMatrix));
        constants.jitterOffsetX = frame.jitter[0];
        constants.jitterOffsetY = frame.jitter[1];
        constants.motionVectorScaleX = frame.mv_scale[0];
        constants.motionVectorScaleY = frame.mv_scale[1];
        constants.resetHistory = frame.reset;
        constants.frameRenderTime = frame.frame_time_ms;
        check_xefg(api.tag_constants(ctx, current_present_id, &constants), "xefgSwapChainTagFrameConstants");

        auto tag_tex = [&](xefg_swapchain_resource_type_t type, ID3D12Resource* res, D3D12_RESOURCE_STATES state) {
            xefg_swapchain_d3d12_resource_data_t data{};
            data.type = type;
            data.validity = XEFG_SWAPCHAIN_RV_UNTIL_NEXT_PRESENT;
            data.resourceBase = {0, 0};
            data.resourceSize = {width, height};
            data.pResource = res;
            data.incomingState = state;
            check_xefg(api.tag_resource(ctx, nullptr, current_present_id, &data), "xefgSwapChainD3D12TagFrameResource");
        };
        tag_tex(XEFG_SWAPCHAIN_RES_HUDLESS_COLOR, color, D3D12_RESOURCE_STATE_COPY_SOURCE);
        tag_tex(XEFG_SWAPCHAIN_RES_DEPTH, depth, shader_resource);
        tag_tex(XEFG_SWAPCHAIN_RES_MOTION_VECTOR, motion, shader_resource);

        ComPtr<ID3D12Resource> target;
        check_hr(swapchain->GetBuffer(swapchain->GetCurrentBackBufferIndex(), IID_PPV_ARGS(&target)),
                 "Get XeFG back buffer");
        check_hr(allocator->Reset(), "Reset copy allocator");
        check_hr(command_list->Reset(allocator.Get(), nullptr), "Reset copy list");
        D3D12_RESOURCE_BARRIER barrier{};
        barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_TRANSITION;
        barrier.Transition = {target.Get(), D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                              D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST};
        command_list->ResourceBarrier(1, &barrier);
        command_list->CopyResource(target.Get(), color);
        std::swap(barrier.Transition.StateBefore, barrier.Transition.StateAfter);
        command_list->ResourceBarrier(1, &barrier);
        check_hr(command_list->Close(), "Close copy list");
        ID3D12CommandList* lists[] = {command_list.Get()};
        queue->ExecuteCommandLists(1, lists);
        check_hr(queue->Signal(fence.Get(), ++fence_value), "Signal XeFG copy");
        wait_fence(fence_value);

        check_xefg(api.set_present_id(ctx, current_present_id), "xefgSwapChainSetPresentId");
        if (xell && api.xell_marker) {
            api.xell_marker(xell, current_present_id, XELL_RENDERSUBMIT_END);
            api.xell_marker(xell, current_present_id, XELL_PRESENT_START);
        }
        const HRESULT hr = swapchain->Present(1, 0);
        if (xell && api.xell_marker) {
            api.xell_marker(xell, current_present_id, XELL_PRESENT_END);
        }
        check_hr(hr, "Present XeFG swap chain");

        xefg_swapchain_present_status_t status{};
        const auto st = api.get_last_status(ctx, &status);
        receipt[0] = (st == XEFG_SWAPCHAIN_RESULT_SUCCESS) ? static_cast<int32_t>(status.frameGenResult) : static_cast<int32_t>(st);
        receipt[1] = static_cast<int32_t>(status.framesPresented);
        receipt[2] = static_cast<int32_t>(status.isFrameGenEnabled);
        receipt[3] = static_cast<int32_t>(hr);
    }
};
} // namespace

extern "C" int aether_xefg_probe(
    const wchar_t* bin_dir, ID3D12Device* device, uint32_t* counters, char* error, size_t error_size) {
    std::unique_lock<std::mutex> guard(owner, std::try_to_lock);
    if (!guard.owns_lock()) {
        message(error, error_size, "XeFG is already in use");
        return -1;
    }
    try {
        XefgApi api;
        api.load(bin_dir);
        xefg_swapchain_version_t ver{};
        check_xefg(api.get_version(&ver), "xefgSwapChainGetVersion");
        xefg_swapchain_handle_t ctx = nullptr;
        check_xefg(api.create_context(device, &ctx), "xefgSwapChainD3D12CreateContext");
        xefg_swapchain_properties_t props{};
        const auto pr = api.get_properties(ctx, &props);
        api.destroy(ctx);
        check_xefg(pr, "xefgSwapChainGetProperties");
        counters[0] = ver.major;
        counters[1] = ver.minor;
        counters[2] = ver.patch;
        counters[3] = props.maxSupportedInterpolations;
        counters[4] = api.xell_mod ? 1u : 0u;
        return 0;
    } catch (const std::exception& e) {
        message(error, error_size, e.what());
        return -1;
    }
}

extern "C" Presenter* aether_xefg_open(
    const wchar_t* bin_dir, ID3D12Device* device, HWND window, uint32_t width, uint32_t height,
    char* error, size_t size) {
    try {
        auto result = std::make_unique<Presenter>();
        result->open(bin_dir, device, window, width, height);
        return result.release();
    } catch (const std::exception& e) {
        message(error, size, e.what());
        return nullptr;
    }
}

extern "C" int aether_xefg_mark(
    Presenter* state, uint32_t start, uint32_t index, char* error, size_t size) {
    try {
        if (start) state->begin_frame(index);
        else state->begin_render();
        return 0;
    } catch (const std::exception& e) {
        message(error, size, e.what());
        return -1;
    }
}

extern "C" int aether_xefg_present(
    Presenter* state, ID3D12Resource* color, ID3D12Resource* depth, ID3D12Resource* motion,
    const FrameConstants* frame, int32_t* receipt, char* error, size_t size) {
    try {
        state->present(color, depth, motion, *frame, receipt);
        return 0;
    } catch (const std::exception& e) {
        message(error, size, e.what());
        return -1;
    }
}

extern "C" void aether_xefg_close(Presenter* state) { delete state; }
