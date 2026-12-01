#include <cstdint>
#include <cstdio>
#include <memory>
#include <new>
#include <wrl/client.h>
#include "ffx_api_loader.h"
#include "dx12/ffx_api_dx12.h"
#include "ffx_framegeneration.h"

using Microsoft::WRL::ComPtr;

namespace {
struct Generator {
    HMODULE loader = nullptr;
    HANDLE event = nullptr;
    ffxFunctions api = {};
    ffxContext context = nullptr;
    ComPtr<ID3D12Device> device;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> list;
    ComPtr<ID3D12Fence> fence;
    uint64_t submitted = 0;
    FfxApiDimensions2D size = {};
    char provider[128] = {};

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

    ~Generator() {
        if (submitted) wait(INFINITE);
        if (context) api.DestroyContext(&context, nullptr);
        if (event) CloseHandle(event);
        if (loader) FreeLibrary(loader);
    }
};
}

extern "C" uint32_t aether_framegen_create(
    const wchar_t* path, ID3D12Device* device, ID3D12CommandQueue* queue,
    uint32_t width, uint32_t height, Generator** result, const char** provider, uint64_t* version_id) {
    std::unique_ptr<Generator> fg(new (std::nothrow) Generator);
    if (!fg) return E_OUTOFMEMORY;
    fg->loader = LoadLibraryExW(path, nullptr,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!fg->loader) return HRESULT_FROM_WIN32(GetLastError());
    ffxLoadFunctions(&fg->api, fg->loader);
    if (!fg->api.CreateContext || !fg->api.DestroyContext || !fg->api.Configure ||
        !fg->api.Query || !fg->api.Dispatch) return HRESULT_FROM_WIN32(ERROR_PROC_NOT_FOUND);

    fg->size = {width, height};
    ffxCreateContextDescFrameGenerationVersion version = {};
    version.header.type = FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION_VERSION;
    version.version = FFX_FRAMEGENERATION_VERSION;
    ffxCreateBackendDX12Desc backend = {};
    backend.header = {FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12, &version.header};
    backend.device = device;
    ffxCreateContextDescFrameGeneration desc = {};
    desc.header = {FFX_API_CREATE_CONTEXT_DESC_TYPE_FRAMEGENERATION, &backend.header};
    desc.flags = FFX_FRAMEGENERATION_ENABLE_HIGH_DYNAMIC_RANGE;
    desc.displaySize = fg->size;
    desc.maxRenderSize = fg->size;
    desc.backBufferFormat = FFX_API_SURFACE_FORMAT_R16G16B16A16_FLOAT;
    auto status = fg->api.CreateContext(&fg->context, &desc.header, nullptr);
    if (status) return 0x10000 | status;
    ffxQueryGetProviderVersion query = {};
    query.header.type = FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION;
    status = fg->api.Query(&fg->context, &query.header);
    if (status) return 0x20000 | status;
    if (!query.versionName || !query.versionId) return 0x20000;
    std::snprintf(fg->provider, sizeof(fg->provider), "%s", query.versionName);

    fg->device = device;
    fg->queue = queue;
    HRESULT hr = device->CreateCommandAllocator(
        D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&fg->allocator));
    if (FAILED(hr)) return hr;
    hr = device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, fg->allocator.Get(),
        nullptr, IID_PPV_ARGS(&fg->list));
    if (FAILED(hr)) return hr;
    hr = fg->list->Close();
    if (FAILED(hr)) return hr;
    hr = device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fg->fence));
    if (FAILED(hr)) return hr;
    fg->event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (!fg->event) return HRESULT_FROM_WIN32(GetLastError());
    *version_id = query.versionId;
    *provider = fg->provider;
    *result = fg.release();
    return 0;
}

extern "C" uint32_t aether_framegen_dispatch(
    Generator* fg, ID3D12Resource* color, ID3D12Resource* depth, ID3D12Resource* motion,
    ID3D12Resource* output, uint64_t frame_id, uint32_t reset, const float* camera) {
    ffxConfigureDescFrameGeneration config = {};
    config.header.type = FFX_API_CONFIGURE_DESC_TYPE_FRAMEGENERATION;
    config.flags = FFX_FRAMEGENERATION_FLAG_NO_SWAPCHAIN_CONTEXT_NOTIFY;
    config.frameGenerationEnabled = true;
    config.frameID = frame_id;
    auto status = fg->api.Configure(&fg->context, &config.header);
    if (status) return 0x30000 | status;

    HRESULT hr = fg->allocator->Reset();
    if (FAILED(hr)) return hr;
    hr = fg->list->Reset(fg->allocator.Get(), nullptr);
    if (FAILED(hr)) return hr;
    ffxDispatchDescFrameGenerationPrepareV2 prep = {};
    prep.header.type = FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION_PREPARE_V2;
    prep.frameID = frame_id;
    prep.commandList = fg->list.Get();
    prep.renderSize = fg->size;
    prep.jitterOffset = {camera[0], camera[1]};
    prep.motionVectorScale = {1.0f, 1.0f};
    prep.frameTimeDelta = camera[2];
    prep.reset = reset != 0;
    prep.cameraNear = camera[3];
    prep.cameraFar = camera[4];
    prep.cameraFovAngleVertical = camera[5];
    prep.viewSpaceToMetersFactor = 1.0f;
    prep.depth = ffxApiGetResourceDX12(depth);
    prep.motionVectors = ffxApiGetResourceDX12(motion);
    for (unsigned axis = 0; axis != 3; ++axis) {
        prep.cameraPosition[axis] = camera[6 + axis];
        prep.cameraUp[axis] = camera[9 + axis];
        prep.cameraRight[axis] = camera[12 + axis];
        prep.cameraForward[axis] = camera[15 + axis];
    }
    status = fg->api.Dispatch(&fg->context, &prep.header);
    if (status) {
        fg->list->Close();
        return 0x40000 | status;
    }
    ffxDispatchDescFrameGeneration generate = {};
    generate.header.type = FFX_API_DISPATCH_DESC_TYPE_FRAMEGENERATION;
    generate.commandList = fg->list.Get();
    generate.presentColor = ffxApiGetResourceDX12(color);
    generate.outputs[0] = ffxApiGetResourceDX12(output, FFX_API_RESOURCE_STATE_UNORDERED_ACCESS);
    generate.numGeneratedFrames = 1;
    generate.reset = reset != 0;
    generate.backbufferTransferFunction = FFX_API_BACKBUFFER_TRANSFER_FUNCTION_SCRGB;
    generate.minMaxLuminance[0] = 0.0f;
    generate.minMaxLuminance[1] = 1000.0f;
    generate.frameID = frame_id;
    status = fg->api.Dispatch(&fg->context, &generate.header);
    hr = fg->list->Close();
    if (status) return 0x50000 | status;
    if (FAILED(hr)) return hr;
    ID3D12CommandList* lists[] = {fg->list.Get()};
    fg->queue->ExecuteCommandLists(1, lists);
    hr = fg->queue->Signal(fg->fence.Get(), fg->submitted + 1);
    if (FAILED(hr)) return hr;
    ++fg->submitted;
    return fg->wait(10000);
}

extern "C" void aether_framegen_destroy(Generator* fg) { delete fg; }
