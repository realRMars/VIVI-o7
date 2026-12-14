//! Test one mesh-stage replacement per draw, retaining its order and fragment stage.
//! The private buffers live for the device lifetime on the one graphics queue.
//! All decisions that can fail happen before issuing commands. Oversize records
//! execute the original mesh shader once, with their original arguments.
use super::*;
use crate::pipeline::host::hybrid::{Family, Route};
use crate::mesh_capacity::scratch_barrier as order;
use std::sync::{OnceLock,atomic::{AtomicU64,Ordering::Relaxed}};

// The large partner samples on 556 contained 94,720 and 39,296 lanes.
// Both exceed the 256-group test capacity at 128 lanes per group.
const LIMIT:u32=768;
const SPLIT:u64=27648*LIMIT as u64;
const SIZE:u64=SPLIT+384*4*LIMIT as u64;
const SLOTS:usize=2;
struct Slot { stream:ID3D12Resource, commands:ID3D12Resource }
fn slot() -> Option<&'static Slot> {
    static BANK:OnceLock<Option<Vec<Slot>>>=OnceLock::new();
    static NEXT:AtomicU64=AtomicU64::new(0);
    let bank=BANK.get_or_init(||{
        let host=crate::host::host()?;
        let make=|size|host.uav_buffer(crate::hostmem::Pool::Bind,size);
        (0..SLOTS).map(|_|Some(Slot{stream:make(SIZE)?,commands:make(65536)?})).collect()
    }).as_ref()?;
    bank.get(NEXT.fetch_add(1,Relaxed) as usize % SLOTS)
}
// No readback. Dispatch, indexed draw and the native fallback count share
// nine words. An inactive record is never dereferenced for its dimensions.
const ROUTER:&str=r#"
cbuffer Params:register(b0) {uint capacity; uint perGroup; uint hasCount; uint wanted; uint pad1; uint pad2;}
ByteAddressBuffer args:register(t0);
ByteAddressBuffer counts:register(t1);
RWByteAddressBuffer outputArgs:register(u0);
[numthreads(1,1,1)]
void main(){
    bool active = hasCount==0 || counts.Load(0)!=0;
    uint3 dims=uint3(0,1,1);
    [branch] if(active) dims=args.Load3(0);
    bool native=active && (dims.x!=wanted || dims.x>capacity || dims.y!=1 || dims.z!=1);
    uint x=native ? 0 : dims.x;
    outputArgs.Store3(0,uint3(x,1,1));
    outputArgs.Store4(12,uint4(perGroup*x,1,0,0));
    outputArgs.Store(28,0);
    outputArgs.Store(32,native?1:0);
}
"#;
type Router=(ID3D12RootSignature,ID3D12PipelineState);
pub(crate) fn router()->Option<&'static Router> {
    static PSO:OnceLock<Option<Router>>=OnceLock::new();
    PSO.get_or_init(||crate::indirect::compute_for_hybrid(ROUTER)).as_ref()
}
pub(super) struct Indirect<'a> {
    pub signature:&'a ID3D12CommandSignature, pub args:&'a ID3D12Resource, pub at:u64,
    pub count:Option<(&'a ID3D12Resource,u64)>, pub max:u32, pub stride:u32,
}
fn address(buffer:&ID3D12Resource, at:u64, size:u64)->Option<u64>{
    // SAFETY: both queries borrow the same live GPU buffer.
    let (desc,base)=unsafe{(buffer.GetDesc(),buffer.GetGPUVirtualAddress())};
    if desc.Dimension!=D3D12_RESOURCE_DIMENSION_BUFFER || desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
        || base==0 || !at.is_multiple_of(4) || at.checked_add(size)?>desc.Width{return None}
    base.checked_add(at)
}
static STATS:[[AtomicU64;8];2]=[const{[const{AtomicU64::new(0)};8]};2];
fn eligible(family: Family, x: u32) -> bool {
    x == family.groups() && x <= LIMIT
}
#[test]
fn scopes_never_cross_sizes() {
    assert!(eligible(Family::Primary,740) && eligible(Family::Partner,307));
    for n in [0,1,256,306,308,739,741,LIMIT,LIMIT+1,u32::MAX] {
        assert!(!eligible(Family::Primary,n) && !eligible(Family::Partner,n));
    }
    assert!(!eligible(Family::Primary,307) && !eligible(Family::Partner,740));
    assert!(LIMIT>=740 && SPLIT>=740*27648 && SIZE-SPLIT>=740*128*3*4);
}
pub(crate) fn report() {
    for (family,row) in STATS.iter().enumerate(){
        let [direct,indirect,wrong,missing,oversize,converted,prepared,reserved]=std::array::from_fn(|i|row[i].swap(0,Relaxed));
        tracing::info!(target:"larp_gpu::host", family,direct,indirect,wrong,missing,oversize,converted,prepared,reserved,
                 "VIVI pair route");
    }
}
impl State {
    fn restore_inputs(&self, list:&HostList, route:&Route, compute:bool){
        let l=&list.list;
        for &(i,cs,kind,p) in &route.inputs {
            if cs!=compute {continue}
            let h=&self.sent.had[0][i];
            let v=h.value;
            // SAFETY: all entries validated against the current original root
            // signature before the first command. The replacement root is
            // derived from these exact parameters with stage visibility split.
            unsafe {
                match (compute,kind) {
                    (true,1)=>l.SetComputeRootShaderResourceView(p,v),
                    (false,1)=>l.SetGraphicsRootShaderResourceView(p,v),
                    (true,2)=>l.SetComputeRootConstantBufferView(p,v),
                    (false,2)=>l.SetGraphicsRootConstantBufferView(p,v),
                    (true,3)=>l.SetComputeRootUnorderedAccessView(p,v),
                    (false,3)=>l.SetGraphicsRootUnorderedAccessView(p,v),
                    (true,4)=>l.SetComputeRootDescriptorTable(p,D3D12_GPU_DESCRIPTOR_HANDLE{ptr:v}),
                    (false,4)=>l.SetGraphicsRootDescriptorTable(p,D3D12_GPU_DESCRIPTOR_HANDLE{ptr:v}),
                    (true,5)=>l.SetComputeRoot32BitConstants(p,h.words.len() as u32,h.words.as_ptr().cast(),0),
                    (false,5)=>l.SetGraphicsRoot32BitConstants(p,h.words.len() as u32,h.words.as_ptr().cast(),0),
                    _=>unreachable!("unrecognised parameter rejected before recording"),
                }
            }
        }
    }
    pub(super) fn hybrid_draw(&mut self, list:&HostList,p:&HostPipeline,route:&Route,x:u32,args:Option<Indirect<'_>>)->Option<()> {
        let family=usize::from(route.family==Family::Partner);
        let row=&STATS[family];
        row[usize::from(args.is_some())].fetch_add(1,Relaxed);
        if args.is_none() && !eligible(route.family,x) {
            row[2].fetch_add(1,Relaxed);
            return None;
        }
        if self.host_pipeline!=p.pso.as_raw() as usize || self.host_roots[0]!=p.root.as_raw() as usize ||
            route.inputs.iter().any(|&(i,_,kind,_)|self.sent.had[0].get(i).is_none_or(|h|h.kind!=kind)) {
            row[3].fetch_add(1,Relaxed);return None
        }
        if args.as_ref().is_some_and(|a|a.max!=1 || a.stride<12 || !a.stride.is_multiple_of(4)) {
            row[4].fetch_add(1,Relaxed);return None
        }
        let graphics=&route.raster;
        let selected=&route.cs;
        let indirect=if let Some(a)=args {
            let src=address(a.args,a.at,12)?;
            let count=if let Some((res,at))=a.count {address(res,at,4)?} else {src};
            Some((a,src,count,router()?,host_signature(2,12)?,host_signature(1,20)?))
        } else {None};
        let (dummy,data)=list.scratch(16)?;
        let slot=slot()?;
        let l=&list.list;
        let l7=&list.list7;
        let stream=&slot.stream;
        let commands=&slot.commands;
        let base=address(stream,0,SIZE)?;
        let command_va=address(commands,0,36)?;
        list.keep_pipeline(selected,&route.cs_root);
        list.keep_pipeline(graphics,&route.vs_root);
        let read=D3D12_BARRIER_SYNC_VERTEX_SHADING | D3D12_BARRIER_SYNC_INDEX_INPUT;
        let access=D3D12_BARRIER_ACCESS_SHADER_RESOURCE | D3D12_BARRIER_ACCESS_INDEX_BUFFER;
        let cs=D3D12_BARRIER_SYNC_COMPUTE_SHADING;
        let write=D3D12_BARRIER_ACCESS_UNORDERED_ACCESS;
        let exec=D3D12_BARRIER_SYNC_EXECUTE_INDIRECT;
        let arg=D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT;
        // SAFETY: private scratch is ordered from its previous consumer on
        // this direct queue. No encode-time state assumption spans lists.
        // All offsets are bounded before recording or in the GPU router.
        // The original root and PSO remain valid for out-of-range records.
        unsafe {
            data.write_bytes(0,16);
            if let Some((a,src,count,(root,ps),_,_))=&indirect {
                let constants=[LIMIT,route.indices,u32::from(a.count.is_some()),route.family.groups(),0,0];
                order(l7,commands,exec,cs,arg,write);
                order(l7,a.args,exec,cs,arg,D3D12_BARRIER_ACCESS_SHADER_RESOURCE);
                if let Some((c,_))=a.count && c.as_raw()!=a.args.as_raw(){
                    order(l7,c,exec,cs,arg,D3D12_BARRIER_ACCESS_SHADER_RESOURCE);
                }
                l.SetComputeRootSignature(root);
                l.SetPipelineState(ps);
                l.SetComputeRoot32BitConstants(0,6,constants.as_ptr().cast(),0);
                l.SetComputeRootShaderResourceView(1,*src);
                l.SetComputeRootShaderResourceView(2,*count);
                l.SetComputeRootUnorderedAccessView(3,command_va);
                l.SetComputeRootUnorderedAccessView(4,command_va+256);
                l.Dispatch(1,1,1);
                order(l7,commands,cs,exec,write,arg);
                order(l7,a.args,cs,exec,D3D12_BARRIER_ACCESS_SHADER_RESOURCE,arg);
                if let Some((c,_))=a.count && c.as_raw()!=a.args.as_raw(){
                    order(l7,c,cs,exec,D3D12_BARRIER_ACCESS_SHADER_RESOURCE,arg);
                }
                l.SetPipelineState(&p.pso);
                l.ExecuteIndirect(a.signature,1,a.args,a.at,Some(commands),32);
            }
            order(l7,stream,read,cs,access,write);
            l.SetComputeRootSignature(&route.cs_root);
            l.SetPipelineState(selected);
            self.restore_inputs(list,route,true);
            l.SetComputeRootUnorderedAccessView(route.output,base);
            l.SetComputeRootUnorderedAccessView(route.output+1,base+SPLIT);
            l.SetComputeRoot32BitConstant(route.output+2,0,0);
            l.SetComputeRootShaderResourceView(route.output+3,dummy);
            if let Some((_,_,_,_,dispatch,_))=&indirect {
                l.ExecuteIndirect(dispatch.as_ref(),1,commands,0,None,0);
            } else {l.Dispatch(x,1,1)}
            order(l7,stream,cs,read,write,access);
            l.SetGraphicsRootSignature(&route.vs_root);
            l.SetPipelineState(graphics);
            self.restore_inputs(list,route,false);
            l.SetGraphicsRootShaderResourceView(route.stream,base);
            l.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            l.IASetIndexBuffer(Some(&D3D12_INDEX_BUFFER_VIEW {
                BufferLocation:base+SPLIT,SizeInBytes:(SIZE-SPLIT) as u32,
                Format:windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT}));
            if let Some((_,_,_,_,_,draw))=&indirect {
                l.ExecuteIndirect(draw.as_ref(),1,commands,12,None,0);
                row[6].fetch_add(1,Relaxed);
            } else {
                l.DrawIndexedInstanced(x*route.indices,1,0,0,0);
                row[5].fetch_add(1,Relaxed);
                row[7].fetch_add(u64::from(x)*u64::from(route.stride+4*route.indices),Relaxed);
            }
        }
        if self.topology_set && self.topology!=4 {
            let previous=self.topology;
            self.topology_set=false;
            self.set_topology(list,previous);
        }
        self.host_pipeline=0;
        self.host_roots=[0;2];
        self.input_index=None;
        self.sent.begin(true);
        self.sent.begin(false);
        Some(())
    }
}
