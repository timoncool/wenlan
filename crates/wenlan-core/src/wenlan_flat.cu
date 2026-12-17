#include <sqlite3ext.h>
SQLITE_EXTENSION_INIT1
#include <cuda_runtime.h>
#include <cublas_v2.h>
#include <cub/device/device_batched_topk.cuh>
#include <cub/device/device_topk.cuh>
#include <thrust/iterator/counting_iterator.h>
#include <thrust/iterator/transform_iterator.h>
#include <thrust/sequence.h>
#include <thrust/execution_policy.h>
#include <algorithm>
#include <numeric>
#include <stdexcept>
#include <string>
#include <vector>
#include <unordered_map>
#include <cmath>
#include <cstdlib>

namespace {
using Id=sqlite3_int64;
#ifndef WENLAN_DIM
#define WENLAN_DIM 768
#endif
constexpr int D=WENLAN_DIM, TILE=1024;
void check(cudaError_t rc){if(rc!=cudaSuccess) throw std::runtime_error(cudaGetErrorString(rc));}
void blas(cublasStatus_t rc){if(rc!=CUBLAS_STATUS_SUCCESS) throw std::runtime_error(cublasGetStatusString(rc));}
bool flag(const char* key){auto p=std::getenv(key);return p&&std::string(p)=="1";}
template<class T> struct Buffer {
    T* p=nullptr; size_t cap=0;
    Buffer()=default; Buffer(const Buffer&)=delete;
    ~Buffer(){if(p)cudaFree(p);}
    T* reserve(size_t n,bool keep=false){
        if(n<=cap)return p;
        T* next=nullptr;check(cudaMalloc(&next,n*sizeof(T)));
        if(p&&keep) {
            auto rc=cudaMemcpy(next,p,cap*sizeof(T),cudaMemcpyDeviceToDevice);
            if(rc!=cudaSuccess){cudaFree(next);check(rc);}
        }
        if(p)cudaFree(p);p=next;cap=n;return p;
    }
};
template<class T> struct Stride {
    T p;int n;
    __host__ __device__ T operator()(int i)const{return p+i*n;}
};
template<class T> auto segments(T p,int n){
    return thrust::make_transform_iterator(thrust::counting_iterator<int>(0),Stride<T>{p,n});
}
struct Stmt {
    sqlite3_stmt* s=nullptr;
    Stmt(sqlite3* db,const char* sql){
        if(sqlite3_prepare_v2(db,sql,-1,&s,nullptr)!=SQLITE_OK)throw std::runtime_error(sqlite3_errmsg(db));
    }
    ~Stmt(){sqlite3_finalize(s);}
    bool row(){
        int rc=sqlite3_step(s);
        if(rc==SQLITE_ROW)return true;
        if(rc!=SQLITE_DONE)throw std::runtime_error(sqlite3_errmsg(sqlite3_db_handle(s)));
        return false;
    }
};
void normalize(float* dst,const void* src,int bytes){
    if(!src||bytes!=D*sizeof(float))throw std::runtime_error("unexpected vector dimension");
    std::memcpy(dst,src,bytes);
    float norm=std::inner_product(dst,dst+D,dst,0.f);
    if(!std::isfinite(norm)||norm<=0)throw std::runtime_error("invalid vector norm");
    float scale=1/std::sqrt(norm);for(int j=0;j<D;j++)dst[j]*=scale;
}
struct Flat {
    bool cards=false;
    cublasHandle_t h=nullptr;
    Buffer<float> matrix,q,scores,local,top;
    Buffer<int> ids,picked;
    Buffer<unsigned char> scratch;
    std::vector<Id> rows;
    std::unordered_map<Id,int> pos;
    Id cursor=-1;
    ~Flat(){if(h)cublasDestroy(h);}
    void refresh(sqlite3* db){
        if(cards && cursor>=0)return;
        Stmt last(db,"SELECT coalesce(max(seq),0) FROM wenlan_flat_log");last.row();
        Id end=sqlite3_column_int64(last.s,0);
        if(cursor==end)return;
        bool reset=cursor<0||cursor>end;
        if(reset){rows.clear();pos.clear();}
        if(reset && !cards && !matrix.cap){
            Stmt size(db,"SELECT count(*) FROM memories NOT INDEXED");
            if(size.row()){
                auto count=sqlite3_column_int64(size.s,0);
                if(count>0 && count<4000000){
                    matrix.reserve(((size_t(count)+65535)/65536)*65536*D);
                    rows.reserve(count);pos.reserve(count);
                }
            }
        }
        Stmt st(db,cards?"SELECT rowid,vector FROM studio_cards":reset?"SELECT rowid,embedding FROM memories WHERE embedding IS NOT NULL":
            "SELECT d.rid,m.embedding FROM (SELECT DISTINCT rid FROM wenlan_flat_log WHERE seq>?1) d LEFT JOIN memories m ON m.rowid=d.rid");
        if(!reset)sqlite3_bind_int64(st.s,1,cursor);
        std::vector<float> host;
        host.reserve(D*4096);
        auto flush=[&]{
            if(host.empty())return;
            size_t required=rows.size()*D;
            if(required>matrix.cap)matrix.reserve(((required+D*65536-1)/(D*65536))*D*65536,true);
            check(cudaMemcpy(matrix.p+required-host.size(),host.data(),host.size()*sizeof(float),cudaMemcpyHostToDevice));
            host.clear();
        };
        while(st.row()){
            Id id=sqlite3_column_int64(st.s,0);
            auto it=pos.find(id);
            if(it!=pos.end()){
                flush();
                int slot=it->second;Id back=rows.back();
                if(back!=id){
                    check(cudaMemcpy(matrix.p+size_t(slot)*D,matrix.p+(rows.size()-1)*D,D*sizeof(float),cudaMemcpyDeviceToDevice));
                    rows[slot]=back;pos[back]=slot;
                }
                rows.pop_back();pos.erase(id);
            }
            if(sqlite3_column_type(st.s,1)==SQLITE_NULL)continue;
            pos[id]=int(rows.size());rows.push_back(id);
            size_t off=host.size();host.resize(off+D);
            normalize(host.data()+off,sqlite3_column_blob(st.s,1),sqlite3_column_bytes(st.s,1));
            if(host.size()>=4096*D)flush();
        }
        flush();cursor=sqlite3_get_autocommit(db)?end:-1;
    }
    // All indexed passages vs batches of entity pages. Return candidate rowids
    // only. Scope/version and textual evidence are checked by Steep, not here.
    std::string candidates(sqlite3* db,const char* space,int k){
        if(!space||k<1||k>128)throw std::runtime_error("invalid candidate request");
        check(cudaSetDevice(0));if(!h)blas(cublasCreate(&h));
        refresh(db);
        const int n=int(rows.size());
        if(!n)return "[]";
        k=std::min(k,n);
        const int pack=std::max(1,std::min(64,67108864/n));
        Stmt st(db,"SELECT rowid,embedding FROM pages NOT INDEXED WHERE kind='entity' AND status='active' AND space=?1 AND embedding IS NOT NULL ORDER BY rowid");
        sqlite3_bind_text(st.s,1,space,-1,SQLITE_TRANSIENT);
        std::vector<float> host(size_t(pack)*D);
        std::vector<Id> pages(pack);
        std::vector<int> result(pack*k);
        std::string json="[";
        auto seq=thrust::counting_iterator<int>(0);
        auto env=cuda::std::execution::env{cuda::execution::require(
            cuda::execution::determinism::not_guaranteed,cuda::execution::tie_break::unspecified,
            cuda::execution::output_ordering::unsorted)};
        for(;;){
            int count=0;
            while(count<pack && st.row()){
                pages[count]=sqlite3_column_int64(st.s,0);
                normalize(host.data()+count*D,sqlite3_column_blob(st.s,1),sqlite3_column_bytes(st.s,1));
                ++count;
            }
            if(!count)break;
            check(cudaMemcpy(q.reserve(count*D),host.data(),sizeof(float)*count*D,cudaMemcpyHostToDevice));
            float a=1,z=0;
            blas(cublasSgemm(h,CUBLAS_OP_T,CUBLAS_OP_N,n,count,D,&a,matrix.p,D,q.p,D,&z,scores.reserve(size_t(count)*n),n));
            top.reserve(count*k);picked.reserve(count*k);
            int blocks=n/TILE,tail=n%TILE,len=blocks*k+tail;
            local.reserve(count*len);ids.reserve(count*len);
            auto dispatch=[&](auto call){
                size_t bytes=0;check(call(nullptr,bytes));scratch.reserve(std::max<size_t>(1,bytes));
                check(call(scratch.p,bytes));
            };
            for(int i=0;i<count;++i){
                float* col=scores.p+i*n;
                float* vals=local.p+i*len;
                int* indices=ids.p+i*len;
                if(blocks)dispatch([&](void* tmp,size_t& size){
                    return cub::DeviceBatchedTopK::MaxPairs(tmp,size,segments(col,TILE),segments(vals,k),
                        segments(seq,TILE),segments(indices,k),cuda::args::constant<TILE>{},
                        cuda::args::immediate{k,cuda::args::bounds<1,128>()},blocks,env);
                });
                if(tail){
                    check(cudaMemcpyAsync(vals+blocks*k,col+blocks*TILE,tail*sizeof(float),cudaMemcpyDeviceToDevice));
                    thrust::sequence(thrust::device,indices+blocks*k,indices+len,blocks*TILE);
                }
                dispatch([&](void* tmp,size_t& size){
                    return cub::DeviceTopK::MaxPairs(tmp,size,vals,top.p+i*k,indices,picked.p+i*k,len,k,env);
                });
            }
            check(cudaMemcpy(result.data(),picked.p,sizeof(int)*count*k,cudaMemcpyDeviceToHost));
            for(int i=0;i<count*k;i++){
                if(json.size()>1)json+=",";
                json+="["+std::to_string(pages[i/k])+","+std::to_string(rows.at(result[i]))+"]";
            }
            if(count<pack)break;
        }
        return json+"]";
    }
    std::string search(sqlite3* db,sqlite3_value* arg,int k){
        check(cudaSetDevice(0));if(!h)blas(cublasCreate(&h));
        refresh(db);
        int n=int(rows.size());k=std::min(k,n);
        if(k<1)return "[]";
        float data[D]; normalize(data,sqlite3_value_blob(arg),sqlite3_value_bytes(arg));
        check(cudaMemcpy(q.reserve(D),data,sizeof(data),cudaMemcpyHostToDevice));
        float a=1.f,z=0.f;
        blas(cublasSgemv(h,CUBLAS_OP_T,D,n,&a,matrix.p,D,q.p,1,&z,scores.reserve(n),1));
        auto env=cuda::std::execution::env{cuda::execution::require(
            cuda::execution::determinism::not_guaranteed,cuda::execution::tie_break::unspecified,
            cuda::execution::output_ordering::unsorted)};
        auto dispatch=[&](auto call){
            size_t bytes=0;check(call(nullptr,bytes));scratch.reserve(std::max<size_t>(1,bytes));
            check(call(scratch.p,bytes));
        };
        top.reserve(k);picked.reserve(k);
        auto finish=[&](float* keys,auto indices,int count){
            dispatch([&](void* tmp,size_t& size){
                return cub::DeviceTopK::MaxPairs(tmp,size,keys,top.p,indices,picked.p,count,k,env);
            });
        };
        auto seq=thrust::counting_iterator<int>(0);
        if(flag("WENLAN_TILED")&&n>=2*TILE&&k<=128){
            int blocks=n/TILE,tail=n%TILE,len=blocks*k+tail;
            local.reserve(len);ids.reserve(len);
            dispatch([&](void* tmp,size_t& size){
                return cub::DeviceBatchedTopK::MaxPairs(tmp,size,segments(scores.p,TILE),segments(local.p,k),
                    segments(seq,TILE),segments(ids.p,k),cuda::args::constant<TILE>{},
                    cuda::args::immediate{k,cuda::args::bounds<1,128>()},blocks,env);
            });
            if(tail){
                check(cudaMemcpy(local.p+blocks*k,scores.p+blocks*TILE,tail*sizeof(float),cudaMemcpyDeviceToDevice));
                thrust::sequence(thrust::device,ids.p+blocks*k,ids.p+len,blocks*TILE);
            }
            finish(local.p,ids.p,len);
        }else finish(scores.p,seq,n);
        std::vector<float> values(k);std::vector<int> idx(k),order(k);
        check(cudaMemcpy(values.data(),top.p,k*sizeof(float),cudaMemcpyDeviceToHost));
        check(cudaMemcpy(idx.data(),picked.p,k*sizeof(int),cudaMemcpyDeviceToHost));
        std::iota(order.begin(),order.end(),0);
        std::sort(order.begin(),order.end(),[&](int i,int j){
            return values[i]==values[j]?idx[i]<idx[j]:values[i]>values[j];
        });
        std::string json="[";
        for(int i:order){if(json.size()>1)json+=",";json+=std::to_string(rows.at(idx[i]));}
        return json+"]";
    }
};
void knn(sqlite3_context* ctx,int,sqlite3_value** args){
    auto f=static_cast<Flat*>(sqlite3_user_data(ctx));
    try{
        auto json=f->search(sqlite3_context_db_handle(ctx),args[0],sqlite3_value_int(args[1]));
        sqlite3_result_text(ctx,json.c_str(),-1,SQLITE_TRANSIENT);
    }catch(const std::exception& e){f->cursor=-1;sqlite3_result_error(ctx,e.what(),-1);}
}
}
extern "C" __declspec(dllexport) int sqlite3_extension_init(sqlite3* db,char**,const sqlite3_api_routines* api){
    SQLITE_EXTENSION_INIT2(api);
    auto cards=new Flat;
    cards->cards=true;
    int rc=sqlite3_create_function_v2(db,"wenlan_cards",2,SQLITE_UTF8|SQLITE_DIRECTONLY,cards,
        knn,nullptr,nullptr,[](void* ptr){delete static_cast<Flat*>(ptr);});
    if(rc!=SQLITE_OK)return rc;
    auto index=new Flat;
    rc=sqlite3_create_function_v2(db,"wenlan_kg_candidates",2,SQLITE_UTF8|SQLITE_DIRECTONLY,index,
        [](sqlite3_context* ctx,int,sqlite3_value** args){
            auto f=static_cast<Flat*>(sqlite3_user_data(ctx));
            try{
                auto json=f->candidates(sqlite3_context_db_handle(ctx),reinterpret_cast<const char*>(sqlite3_value_text(args[0])),sqlite3_value_int(args[1]));
                sqlite3_result_text(ctx,json.c_str(),-1,SQLITE_TRANSIENT);
            }catch(const std::exception& e){f->cursor=-1;sqlite3_result_error(ctx,e.what(),-1);}
        },nullptr,nullptr,nullptr);
    if(rc!=SQLITE_OK){delete index;return rc;}
    return sqlite3_create_function_v2(db,"wenlan_knn",2,SQLITE_UTF8|SQLITE_DIRECTONLY,index,
        knn,nullptr,nullptr,[](void* ptr){delete static_cast<Flat*>(ptr);});
}
