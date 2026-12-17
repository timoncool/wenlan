// SPDX-License-Identifier: Apache-2.0
// Dense IDs packed as (lo << 32) | hi; only the undirected community projection.
#include <cuda_runtime.h>
#include <cub/device/device_radix_sort.cuh>
#include <cub/device/device_run_length_encode.cuh>
#include <cstdint>
#include <algorithm>
#include <mutex>
namespace {
struct Buffers {
 cudaStream_t s{};
 void *pool{},*tmp{};
 size_t cap{},scratch{};
 ~Buffers(){cudaFree(tmp);cudaFree(pool);if(s)cudaStreamDestroy(s);}
};
#define CHECK(call) do { auto e=(call); if(e!=cudaSuccess){if(b.s)cudaStreamSynchronize(b.s);return int(e);} }while(0)
}
extern "C" __declspec(dllexport) int wenlan_fold_v1(const uint64_t* keys,int n,uint64_t* out,int* counts,int* size){
 static std::mutex lock;
 static Buffers b;
 std::lock_guard<std::mutex> guard(lock);
 if(n<=0||!keys||!out||!counts||!size)return -1;
 CHECK(cudaSetDevice(0));
 if(!b.s) CHECK(cudaStreamCreateWithFlags(&b.s,cudaStreamNonBlocking));
 size_t bytes=20ull*n+4;
 if(bytes>b.cap){
   CHECK(cudaFree(b.pool));b.pool=nullptr;b.cap=0;
   CHECK(cudaMalloc(&b.pool,bytes));b.cap=bytes;
 }
 auto a=static_cast<uint64_t*>(b.pool),sorted=a+n;
 auto freq=reinterpret_cast<int*>(sorted+n),len=freq+n;
 size_t radix=0,rle=0;
 CHECK(cub::DeviceRadixSort::SortKeys(nullptr,radix,a,sorted,n,0,64,b.s));
 CHECK(cub::DeviceRunLengthEncode::Encode(nullptr,rle,sorted,a,freq,len,n,b.s));
 size_t need=std::max(radix,rle);
 if(need>b.scratch){
   CHECK(cudaFree(b.tmp));b.tmp=nullptr;b.scratch=0;
   CHECK(cudaMalloc(&b.tmp,need));b.scratch=need;
 }
 CHECK(cudaMemcpyAsync(a,keys,8ull*n,cudaMemcpyHostToDevice,b.s));
 CHECK(cub::DeviceRadixSort::SortKeys(b.tmp,radix,a,sorted,n,0,64,b.s));
 CHECK(cub::DeviceRunLengthEncode::Encode(b.tmp,rle,sorted,a,freq,len,n,b.s));
 CHECK(cudaMemcpyAsync(size,len,4,cudaMemcpyDeviceToHost,b.s));
 CHECK(cudaStreamSynchronize(b.s));
 if(*size<=0||*size>n)return -2;
 CHECK(cudaMemcpyAsync(out,a,8ull*(*size),cudaMemcpyDeviceToHost,b.s));
 CHECK(cudaMemcpyAsync(counts,freq,4ull*(*size),cudaMemcpyDeviceToHost,b.s));
 CHECK(cudaStreamSynchronize(b.s));return 0;
}
