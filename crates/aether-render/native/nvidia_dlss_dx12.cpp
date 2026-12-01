#include <windows.h>
#include <d3d12.h>
#include <wrl/client.h>
#include <atomic>
#include <cstdint>
#include <memory>
#include <new>
#include <string>
#include "nvsdk_ngx_helpers_d3d.h"

using Microsoft::WRL::ComPtr;

namespace {
constexpr char project_id[] = "e0052625-be2f-50e1-bbc1-f81833c9709b";
std::atomic_bool active = false;

struct Upscaler {
    ComPtr<ID3D12Device> device;
    ComPtr<ID3D12CommandQueue> queue;
    ComPtr<ID3D12CommandAllocator> allocator;
    ComPtr<ID3D12GraphicsCommandList> list;
    ComPtr<ID3D12Fence> fence;
    NVSDK_NGX_Parameter* parameters = nullptr;
    NVSDK_NGX_Handle* feature = nullptr;
    std::wstring dll_dir;
    std::wstring data_dir;
    const wchar_t* path = nullptr;
    NVSDK_NGX_FeatureCommonInfo info = {};
    HANDLE event = nullptr;
    uint64_t submitted = 0;
    uint32_t width = 0;
    uint32_t height = 0;
    bool initialized = false;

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

    HRESULT submit() {
        HRESULT hr = list->Close();
        if (FAILED(hr)) return hr;
        ID3D12CommandList* lists[] = {list.Get()};
        queue->ExecuteCommandLists(1, lists);
        hr = queue->Signal(fence.Get(), submitted + 1);
        if (FAILED(hr)) return hr;
        ++submitted;
        return wait(10000);
    }

    ~Upscaler() {
        if (submitted) wait(INFINITE);
        if (feature) NVSDK_NGX_D3D12_ReleaseFeature(feature);
        if (parameters) NVSDK_NGX_D3D12_DestroyParameters(parameters);
        if (initialized) NVSDK_NGX_D3D12_Shutdown1(device.Get());
        if (event) CloseHandle(event);
        active.store(false);
    }
};
}

extern "C" uint32_t aether_dlss_create(
    const wchar_t* dll_dir, const wchar_t* data_dir, ID3D12Device* device,
    ID3D12CommandQueue* queue, uint32_t rw, uint32_t rh, uint32_t ow, uint32_t oh,
    Upscaler** result) {
    if (active.exchange(true)) return HRESULT_FROM_WIN32(ERROR_BUSY);
    std::unique_ptr<Upscaler> dlss(new (std::nothrow) Upscaler);
    if (!dlss) {
        active.store(false);
        return E_OUTOFMEMORY;
    }
    dlss->device = device;
    dlss->queue = queue;
    dlss->width = rw;
    dlss->height = rh;
    dlss->dll_dir = dll_dir;
    dlss->data_dir = data_dir;
    dlss->path = dlss->dll_dir.c_str();
    dlss->info.PathListInfo = {&dlss->path, 1};
    auto status = NVSDK_NGX_D3D12_Init_with_ProjectID(
        project_id, NVSDK_NGX_ENGINE_TYPE_CUSTOM, "0.1.0", dlss->data_dir.c_str(),
        device, &dlss->info);
    if (NVSDK_NGX_FAILED(status)) return status;
    dlss->initialized = true;

    status = NVSDK_NGX_D3D12_GetCapabilityParameters(&dlss->parameters);
    if (NVSDK_NGX_FAILED(status)) return status;
    int available = 0;
    status = NVSDK_NGX_Parameter_GetI(
        dlss->parameters, NVSDK_NGX_Parameter_SuperSampling_Available, &available);
    if (NVSDK_NGX_FAILED(status)) return status;
    if (!available) return NVSDK_NGX_Result_FAIL_FeatureNotSupported;

    HRESULT hr = device->CreateCommandAllocator(
        D3D12_COMMAND_LIST_TYPE_DIRECT, IID_PPV_ARGS(&dlss->allocator));
    if (FAILED(hr)) return hr;
    hr = device->CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, dlss->allocator.Get(),
        nullptr, IID_PPV_ARGS(&dlss->list));
    if (FAILED(hr)) return hr;
    hr = device->CreateFence(0, D3D12_FENCE_FLAG_NONE, IID_PPV_ARGS(&dlss->fence));
    if (FAILED(hr)) return hr;
    dlss->event = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (!dlss->event) return HRESULT_FROM_WIN32(GetLastError());

    NVSDK_NGX_DLSS_Create_Params create = {};
    create.Feature = {rw, rh, ow, oh, NVSDK_NGX_PerfQuality_Value_MaxPerf};
    create.InFeatureCreateFlags = NVSDK_NGX_DLSS_Feature_Flags_IsHDR |
        NVSDK_NGX_DLSS_Feature_Flags_MVLowRes | NVSDK_NGX_DLSS_Feature_Flags_AutoExposure;
    status = NGX_D3D12_CREATE_DLSS_EXT(dlss->list.Get(), 1, 1, &dlss->feature,
        dlss->parameters, &create);
    if (NVSDK_NGX_FAILED(status)) return status;
    hr = dlss->submit();
    if (FAILED(hr)) return hr;
    *result = dlss.release();
    return 0;
}

extern "C" uint32_t aether_dlss_dispatch(
    Upscaler* dlss, ID3D12Resource* color, ID3D12Resource* depth,
    ID3D12Resource* motion, ID3D12Resource* output, float jitter_x, float jitter_y,
    uint32_t reset) {
    HRESULT hr = dlss->allocator->Reset();
    if (FAILED(hr)) return hr;
    hr = dlss->list->Reset(dlss->allocator.Get(), nullptr);
    if (FAILED(hr)) return hr;
    NVSDK_NGX_D3D12_DLSS_Eval_Params eval = {};
    eval.Feature.pInColor = color;
    eval.Feature.pInOutput = output;
    eval.pInDepth = depth;
    eval.pInMotionVectors = motion;
    eval.InJitterOffsetX = jitter_x;
    eval.InJitterOffsetY = jitter_y;
    eval.InRenderSubrectDimensions = {dlss->width, dlss->height};
    eval.InMVScaleX = 1.0f;
    eval.InMVScaleY = 1.0f;
    eval.InReset = reset != 0;
    eval.InPreExposure = 1.0f;
    eval.InExposureScale = 1.0f;
    auto status = NGX_D3D12_EVALUATE_DLSS_EXT(dlss->list.Get(), dlss->feature,
        dlss->parameters, &eval);
    if (NVSDK_NGX_FAILED(status)) {
        dlss->list->Close();
        return status;
    }
    return dlss->submit();
}

extern "C" void aether_dlss_destroy(Upscaler* dlss) { delete dlss; }

extern "C" uint32_t aether_dlss_module_path(wchar_t* path, uint32_t capacity) {
    HMODULE module = GetModuleHandleW(L"nvngx_dlss.dll");
    return module ? GetModuleFileNameW(module, path, capacity) : 0;
}
