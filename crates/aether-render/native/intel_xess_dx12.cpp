#include <windows.h>
#include <d3d12.h>
#include <wrl/client.h>
#include <cstdint>
#include <memory>
#include <new>
#include "xess/xess_d3d12.h"

using Microsoft::WRL::ComPtr;

namespace {
struct Upscaler {
    HMODULE module = nullptr;
    xess_context_handle_t context = nullptr;
    decltype(&xessDestroyContext) destroy = nullptr;
    decltype(&xessD3D12Execute) execute = nullptr;
    ComPtr<ID3D12Device> device;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> list;
    ComPtr<ID3D12Fence> fence;
    HANDLE event = nullptr;
    uint64_t submitted = 0;
    xess_2d_t input = {};

    HRESULT wait(DWORD timeout) {
        if (fence->GetCompletedValue() < submitted) {
            HRESULT hr = fence->SetEventOnCompletion(submitted, event);
            if (FAILED(hr)) return hr;
            DWORD result = WaitForSingleObject(event, timeout);
            if (result != WAIT_OBJECT_0)
                return HRESULT_FROM_WIN32(result == WAIT_TIMEOUT ? ERROR_TIMEOUT : GetLastError());
        }
        return device->GetDeviceRemovedReason();
    }

    ~Upscaler() {
        if (submitted) wait(INFINITE);
        if (context) destroy(context);
        if (event) CloseHandle(event);
        if (module) FreeLibrary(module);
    }
};

template<typename T> T symbol(HMODULE module, const char* name) {
    return reinterpret_cast<T>(GetProcAddress(module, name));
}
}

extern "C" int32_t aether_xess_create(
    const wchar_t* path, ID3D12Device* device, ID3D12CommandQueue* queue,
    uint32_t width, uint32_t height, Upscaler** result, uint32_t* input, uint16_t* version) {
    std::unique_ptr<Upscaler> xess(new (std::nothrow) Upscaler);
    if (!xess) return E_OUTOFMEMORY;
    xess->module = LoadLibraryExW(path, nullptr,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!xess->module) return HRESULT_FROM_WIN32(GetLastError());
    auto create = symbol<decltype(&xessD3D12CreateContext)>(xess->module, "xessD3D12CreateContext");
    auto init = symbol<decltype(&xessD3D12Init)>(xess->module, "xessD3D12Init");
    auto get_input = symbol<decltype(&xessGetInputResolution)>(xess->module, "xessGetInputResolution");
    auto get_version = symbol<decltype(&xessGetVersion)>(xess->module, "xessGetVersion");
    auto set_velocity = symbol<decltype(&xessSetVelocityScale)>(xess->module, "xessSetVelocityScale");
    xess->destroy = symbol<decltype(&xessDestroyContext)>(xess->module, "xessDestroyContext");
    xess->execute = symbol<decltype(&xessD3D12Execute)>(xess->module, "xessD3D12Execute");
    if (!create || !init || !get_input || !get_version || !set_velocity ||
        !xess->destroy || !xess->execute) return HRESULT_FROM_WIN32(ERROR_PROC_NOT_FOUND);

    xess_version_t actual = {};
    auto status = get_version(&actual);
    if (status < XESS_RESULT_SUCCESS) return status;
    status = create(device, &xess->context);
    if (status < XESS_RESULT_SUCCESS) return status;
    xess_d3d12_init_params_t options = {};
    options.outputResolution = {width, height};
    options.qualitySetting = XESS_QUALITY_SETTING_PERFORMANCE;
    options.creationNodeMask = 1;
    options.visibleNodeMask = 1;
    status = init(xess->context, &options);
    if (status < XESS_RESULT_SUCCESS) return status;
    status = get_input(xess->context, &options.outputResolution, options.qualitySetting, &xess->input);
    if (status < XESS_RESULT_SUCCESS) return status;
    // XeSS SR uses previous-to-current velocity. Aether stores current-to-previous.
    status = set_velocity(xess->context, -1.0f, -1.0f);
    if (status < XESS_RESULT_SUCCESS) return status;

    xess->device = device;
    xess->queue = queue;
    HRESULT hr = device->CreateCommandAllocator(
        D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&xess->allocator));
    if (FAILED(hr)) return hr;
    hr = device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, xess->allocator.Get(),
        nullptr, IID_PPV_ARGS(&xess->list));
    if (FAILED(hr)) return hr;
    hr = xess->list->Close();
    if (FAILED(hr)) return hr;
    hr = device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&xess->fence));
    if (FAILED(hr)) return hr;
    xess->event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (!xess->event) return HRESULT_FROM_WIN32(GetLastError());

    input[0] = xess->input.x;
    input[1] = xess->input.y;
    version[0] = actual.major;
    version[1] = actual.minor;
    version[2] = actual.patch;
    *result = xess.release();
    return 0;
}

extern "C" int32_t aether_xess_dispatch(
    Upscaler* xess, ID3D12Resource* color, ID3D12Resource* depth,
    ID3D12Resource* motion, ID3D12Resource* output, float jitter_x, float jitter_y,
    uint32_t reset) {
    HRESULT hr = xess->allocator->Reset();
    if (FAILED(hr)) return hr;
    hr = xess->list->Reset(xess->allocator.Get(), nullptr);
    if (FAILED(hr)) return hr;
    xess_d3d12_execute_params_t params = {};
    params.pColorTexture = color;
    params.pDepthTexture = depth;
    params.pVelocityTexture = motion;
    params.pOutputTexture = output;
    params.jitterOffsetX = jitter_x;
    params.jitterOffsetY = jitter_y;
    params.inputWidth = xess->input.x;
    params.inputHeight = xess->input.y;
    params.exposureScale = 1.0f;
    params.resetHistory = reset;
    auto status = xess->execute(xess->context, xess->list.Get(), &params);
    hr = xess->list->Close();
    if (status < XESS_RESULT_SUCCESS) return status;
    if (FAILED(hr)) return hr;
    ID3D12CommandList* lists[] = {xess->list.Get()};
    xess->queue->ExecuteCommandLists(1, lists);
    hr = xess->queue->Signal(xess->fence.Get(), xess->submitted + 1);
    if (FAILED(hr)) return hr;
    ++xess->submitted;
    return xess->wait(10000);
}

extern "C" void aether_xess_destroy(Upscaler* xess) { delete xess; }
