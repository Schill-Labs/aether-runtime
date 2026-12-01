#include <array>
#include <cstdio>
#include <memory>
#include <new>
#include <wrl/client.h>
#include "ffx_api_loader.h"
#include "dx12/ffx_api_dx12.h"
#include "ffx_upscale.h"

using Microsoft::WRL::ComPtr;

namespace {
constexpr unsigned buffers = 3;
constexpr uint32_t loader_error = 0x40000001;
constexpr uint32_t export_error = 0x40000002;
constexpr uint32_t fence_error = 0x40000003;
constexpr uint32_t provider_error = 0x40000004;

struct Slot {
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> list;
    uint64_t submitted = 0;
};

struct Upscaler {
    HMODULE loader = nullptr;
    HANDLE event = nullptr;
    ffxFunctions functions = {};
    ffxContext context = nullptr;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12Fence> fence;
    std::array<Slot, buffers> slots;
    uint64_t submitted = 0;
    int32_t phases = 0;
    char provider[128] = {};

    bool wait(uint64_t value, DWORD timeout) {
        return fence->GetCompletedValue() >= value ||
            (SUCCEEDED(fence->SetEventOnCompletion(value, event)) &&
             WaitForSingleObject(event, timeout) == WAIT_OBJECT_0);
    }

    ~Upscaler() {
        if (submitted) wait(submitted, INFINITE);
        if (context) functions.DestroyContext(&context, nullptr);
        if (event) CloseHandle(event);
        if (loader) FreeLibrary(loader);
    }
};
}

extern "C" uint32_t aether_fsr_create(const wchar_t* path, ID3D12Device* device,
    ID3D12CommandQueue* queue, uint32_t rw, uint32_t rh, uint32_t ow, uint32_t oh,
    Upscaler** result, const char** provider) {
    std::unique_ptr<Upscaler> fsr(new (std::nothrow) Upscaler);
    if (!fsr) return E_OUTOFMEMORY;
    fsr->loader = LoadLibraryExW(path, nullptr,
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!fsr->loader) return loader_error;
    ffxLoadFunctions(&fsr->functions, fsr->loader);
    if (!fsr->functions.CreateContext || !fsr->functions.DestroyContext ||
        !fsr->functions.Query || !fsr->functions.Dispatch) return export_error;

    ffxCreateContextDescUpscaleVersion version = {};
    version.header.type = FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE_VERSION;
    version.version = FFX_UPSCALER_VERSION;
    ffxCreateBackendDX12Desc backend = {};
    backend.header = { FFX_API_CREATE_CONTEXT_DESC_TYPE_BACKEND_DX12, &version.header };
    backend.device = device;
    ffxCreateContextDescUpscale desc = {};
    desc.header = { FFX_API_CREATE_CONTEXT_DESC_TYPE_UPSCALE, &backend.header };
    desc.flags = FFX_UPSCALE_ENABLE_HIGH_DYNAMIC_RANGE | FFX_UPSCALE_ENABLE_AUTO_EXPOSURE;
    desc.maxRenderSize = { rw, rh };
    desc.maxUpscaleSize = { ow, oh };
    auto rc = fsr->functions.CreateContext(&fsr->context, &desc.header, nullptr);
    if (rc) return rc;

    ffxQueryGetProviderVersion query = {};
    query.header.type = FFX_API_QUERY_DESC_TYPE_GET_PROVIDER_VERSION;
    rc = fsr->functions.Query(&fsr->context, &query.header);
    if (rc) return rc;
    if (!query.versionName || !query.versionId) return provider_error;
    std::snprintf(fsr->provider, sizeof fsr->provider, "%s", query.versionName);
    ffxQueryDescUpscaleGetJitterPhaseCount phases = {};
    phases.header.type = FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTERPHASECOUNT;
    phases.renderWidth = rw;
    phases.displayWidth = ow;
    phases.pOutPhaseCount = &fsr->phases;
    rc = fsr->functions.Query(&fsr->context, &phases.header);
    if (rc) return rc;
    if (fsr->phases <= 0) return provider_error;

    fsr->queue = queue;
    auto hr = device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&fsr->fence));
    if (FAILED(hr)) return hr;
    fsr->event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (!fsr->event) return fence_error;
    for (auto& slot : fsr->slots) {
        hr = device->CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&slot.allocator));
        if (FAILED(hr)) return hr;
        hr = device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, slot.allocator.Get(),
            nullptr, IID_PPV_ARGS(&slot.list));
        if (FAILED(hr)) return hr;
        hr = slot.list->Close();
        if (FAILED(hr)) return hr;
    }
    *provider = fsr->provider;
    *result = fsr.release();
    return 0;
}

extern "C" uint32_t aether_fsr_jitter(Upscaler* fsr, uint32_t index, float* offset) {
    ffxQueryDescUpscaleGetJitterOffset jitter = {};
    jitter.header.type = FFX_API_QUERY_DESC_TYPE_UPSCALE_GETJITTEROFFSET;
    jitter.index = index % static_cast<uint32_t>(fsr->phases);
    jitter.phaseCount = fsr->phases;
    jitter.pOutX = &offset[0];
    jitter.pOutY = &offset[1];
    return fsr->functions.Query(&fsr->context, &jitter.header);
}

extern "C" uint32_t aether_fsr_dispatch(Upscaler* fsr, ID3D12Resource* color,
    ID3D12Resource* depth, ID3D12Resource* motion, ID3D12Resource* output,
    uint32_t rw, uint32_t rh, uint32_t ow, uint32_t oh, const float* parameters, uint32_t reset) {
    auto& slot = fsr->slots[fsr->submitted % buffers];
    if (slot.submitted && !fsr->wait(slot.submitted, 5000)) return fence_error;
    auto hr = slot.allocator->Reset();
    if (FAILED(hr)) return hr;
    hr = slot.list->Reset(slot.allocator.Get(), nullptr);
    if (FAILED(hr)) return hr;

    constexpr auto read = FFX_API_RESOURCE_STATE_PIXEL_COMPUTE_READ;
    ffxDispatchDescUpscale params = {};
    params.header.type = FFX_API_DISPATCH_DESC_TYPE_UPSCALE;
    params.commandList = slot.list.Get();
    params.color = ffxApiGetResourceDX12(color, read);
    params.depth = ffxApiGetResourceDX12(depth, read);
    params.motionVectors = ffxApiGetResourceDX12(motion, read);
    params.output = ffxApiGetResourceDX12(output, FFX_API_RESOURCE_STATE_UNORDERED_ACCESS,
        FFX_API_RESOURCE_USAGE_UAV);
    params.renderSize = { rw, rh };
    params.upscaleSize = { ow, oh };
    params.jitterOffset = { parameters[0], parameters[1] };
    params.motionVectorScale = { 1.0f, 1.0f };
    params.frameTimeDelta = parameters[2];
    params.cameraNear = parameters[3];
    params.cameraFar = parameters[4];
    params.cameraFovAngleVertical = parameters[5];
    params.preExposure = 1.0f;
    params.viewSpaceToMetersFactor = 1.0f;
    params.reset = reset != 0;
    auto rc = fsr->functions.Dispatch(&fsr->context, &params.header);
    hr = slot.list->Close();
    if (rc) return rc;
    if (FAILED(hr)) return hr;

    ID3D12CommandList* list = slot.list.Get();
    fsr->queue->ExecuteCommandLists(1, &list);
    hr = fsr->queue->Signal(fsr->fence.Get(), fsr->submitted + 1);
    if (FAILED(hr)) return hr;
    slot.submitted = ++fsr->submitted;
    return 0;
}

extern "C" void aether_fsr_destroy(Upscaler* upscaler) {
    delete upscaler;
}
