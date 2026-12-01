#include <Windows.h>
#include <d3d12.h>
#include <dxgi1_6.h>
#include <wrl/client.h>
#include <cstdio>
#include "xess_fg/xefg_swapchain_d3d12.h"

using Microsoft::WRL::ComPtr;
template <typename T> T load(HMODULE dll, const char* name) {
    return reinterpret_cast<T>(GetProcAddress(dll, name));
}
int wmain(int argc, wchar_t** argv) {
    if (argc != 2) return 2;
    const auto dll = LoadLibraryExW(argv[1], nullptr, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!dll) { std::fprintf(stderr,"LoadLibraryExW: %lu\n",GetLastError()); return 2; }
    const auto version = load<decltype(&xefgSwapChainGetVersion)>(dll,"xefgSwapChainGetVersion");
    const auto create = load<decltype(&xefgSwapChainD3D12CreateContext)>(dll,"xefgSwapChainD3D12CreateContext");
    const auto properties = load<decltype(&xefgSwapChainGetProperties)>(dll,"xefgSwapChainGetProperties");
    const auto destroy = load<decltype(&xefgSwapChainDestroy)>(dll,"xefgSwapChainDestroy");
    if (!version || !create || !properties || !destroy) return 2;

    ComPtr<IDXGIFactory6> factory;
    if (FAILED(CreateDXGIFactory2(0,IID_PPV_ARGS(&factory)))) return 2;
    ComPtr<IDXGIAdapter1> adapter;
    if (FAILED(factory->EnumAdapterByGpuPreference(0,DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,IID_PPV_ARGS(&adapter)))) return 2;
    DXGI_ADAPTER_DESC1 description{};
    if (FAILED(adapter->GetDesc1(&description))) return 2;
    ComPtr<ID3D12Device> device;
    if (FAILED(D3D12CreateDevice(adapter.Get(),D3D_FEATURE_LEVEL_12_0,IID_PPV_ARGS(&device)))) return 2;
    D3D12_FEATURE_DATA_SHADER_MODEL sm{D3D_SHADER_MODEL_6_4};
    const auto shader_check = device->CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL,&sm,sizeof(sm));
    xefg_swapchain_handle_t state = nullptr;
    xefg_swapchain_version_t v{};
    xefg_swapchain_properties_t props{};
    const auto version_status = version(&v);
    const auto create_status = create(device.Get(), &state);
    const auto properties_status = state ? properties(state,&props) : XEFG_SWAPCHAIN_RESULT_ERROR_INVALID_CONTEXT;
    if (state) destroy(state);
    std::printf("{\"adapter\":\"%ls\",\"vendor\":%u,\"shader_model_6_4\":%s,\"xefg_version\":[%u,%u,%u],\"version_status\":%d,\"create_status\":%d,\"properties_status\":%d,\"max_interpolations\":%u}\n",
        description.Description,description.VendorId,SUCCEEDED(shader_check) && sm.HighestShaderModel >= D3D_SHADER_MODEL_6_4 ? "true" : "false",
        v.major,v.minor,v.patch,version_status,create_status,properties_status,props.maxSupportedInterpolations);
    FreeLibrary(dll);
    return create_status == XEFG_SWAPCHAIN_RESULT_SUCCESS && properties_status == XEFG_SWAPCHAIN_RESULT_SUCCESS && props.maxSupportedInterpolations ? 0 : 1;
}
