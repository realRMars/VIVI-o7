//! Isolated phase experiment. Keep the original pipeline alongside the pair.
//! The sidecar translator owns its own switches and writes no shared caches.
use super::*;
use nomesh_screen::emit as nm;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family { Primary, Partner }
impl Family {
    fn select(mesh: &str, pixel: &str, targets: u32) -> Option<Self> {
        if targets != 6 || !crate::mesh_capacity::family_pair(mesh, pixel) { return None; }
        match mesh {
            "674e860f9713b8ce" => Some(Self::Primary),
            "dbbc6ccc56963935" => Some(Self::Partner),
            _ => None,
        }
    }
    // Only shapes found in the costly samples. A mesh ID by itself
    // also selects tiny draws and several other fragment programs.
    pub(crate) fn groups(self) -> u32 {
        match self { Self::Primary => 740, Self::Partner => 307 }
    }
    fn enabled(self) -> bool {
        static MODE: OnceLock<bool> = OnceLock::new();
        *MODE.get_or_init(|| std::env::var("VIVI_COMPUTE").as_deref()==Ok("heavy"))
    }
}
pub(crate) struct Route {
    pub(crate) family: Family,
    pub(crate) cs: ID3D12PipelineState,
    pub(crate) cs_root: ID3D12RootSignature,
    pub(crate) raster: ID3D12PipelineState,
    pub(crate) vs_root: ID3D12RootSignature,
    pub(crate) inputs: Vec<(usize,bool,u8,u32)>,
    pub(crate) output: u32,
    pub(crate) stream: u32,
    pub(crate) stride: u32,
    pub(crate) indices: u32,
}
fn raw(kind:D3D12_ROOT_PARAMETER_TYPE, register:u32, visibility:D3D12_SHADER_VISIBILITY) -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType:kind, ShaderVisibility:visibility,
        Anonymous:D3D12_ROOT_PARAMETER1_0{Descriptor:D3D12_ROOT_DESCRIPTOR1{
            ShaderRegister:register, RegisterSpace:nm::MESH_EMU_SPACE, Flags:D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE}},
    }
}
fn bytes(v:&[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE{pShaderBytecode:v.as_ptr().cast(),BytecodeLength:v.len()}
}
pub(super) fn build(mesh:&Shader, pixel:&Shader, original:&Translated, fragment:&Translated,
    g:&GraphicsState, params:&[D3D12_ROOT_PARAMETER1], samplers:&[D3D12_STATIC_SAMPLER_DESC]) -> Option<Route> {
    let family=Family::select(&mesh.hash,&pixel.hash,g.targets.NumRenderTargets)?;
    let host=host()?;
    let h=&original.host;
    if !family.enabled() || !host.is_discrete_nvidia() || g.depth_bounds || g.samples.Count != 1
        || original.replaced || original.stores || original.stores_images || original.stores_by_address
        || !h.root_uavs.is_empty() || !h.direct_constants.is_empty() {return None}
    static INIT:std::sync::Once=std::sync::Once::new();
    INIT.call_once(||{
        nm::set_host_nvidia(true);
        nm::set_host_wave_range(32,32);
        nm::set_mesh_emulation(true);
        nm::set_view_heap_limit(larp_shader::emit::view_heap_limit());
        nm::set_view_title_limit(larp_shader::emit::view_title_limit());
    });
    let translated=nm::translate(&mesh.container).ok()?;
    let meta=translated.mesh_emu.as_ref()?;
    if !meta.reads_group_id || meta.group_bytes()>27648 || meta.max_primitives>128 || meta.max_primitives==0 {return None}
    let mut f=nm::translate_mesh_fused_index(&mesh.container,meta).ok()?;
    // Different crate types. Compare the complete binding contract at PSO creation.
    macro_rules! differs { ($($a:ident),*)=>{ $(format!("{:?}",h.$a)!=format!("{:?}",f.$a))||* } }
    if differs!(root_cbvs,root_srvs,root_uavs,user_data,samplers,static_samplers,root_indexed_views,
                half_views,constant_reads,slot_views) {return None}
    let mut vs=nm::unpack_vertex_shader_indexed(meta,Some(&fragment.host.dxil)).ok()?;
    let mut validator=nm::validator::Validator::load(nm::validator::Validator::default_path().as_deref()).ok()?;
    validator.validate(&mut f.dxil).ok()?;
    validator.validate(&mut vs).ok()?;
    let mut cp=Vec::new();
    let mut gp=Vec::new();
    let mut inputs=Vec::new();
    for (i,mut p) in params.iter().copied().enumerate() {
        let compute=p.ShaderVisibility==D3D12_SHADER_VISIBILITY_MESH;
        let dst=if compute {p.ShaderVisibility=D3D12_SHADER_VISIBILITY_ALL; &mut cp}
            else if p.ShaderVisibility==D3D12_SHADER_VISIBILITY_PIXEL {&mut gp} else {return None};
        let kind=match p.ParameterType {
            D3D12_ROOT_PARAMETER_TYPE_SRV=>1, D3D12_ROOT_PARAMETER_TYPE_CBV=>2,
            D3D12_ROOT_PARAMETER_TYPE_UAV=>3, D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE=>4,
            D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS=>5, _=>return None,
        };
        inputs.push((i,compute,kind,dst.len() as u32));
        dst.push(p);
    }
    let mut csamp=Vec::new();
    let mut psamp=Vec::new();
    for mut s in samplers.iter().copied() {
        match s.ShaderVisibility {
            D3D12_SHADER_VISIBILITY_MESH=>{s.ShaderVisibility=D3D12_SHADER_VISIBILITY_ALL;csamp.push(s)},
            D3D12_SHADER_VISIBILITY_PIXEL=>psamp.push(s),
            _=>return None,
        }
    }
    let output=cp.len() as u32;
    let stream=gp.len() as u32;
    cp.push(raw(D3D12_ROOT_PARAMETER_TYPE_UAV,0,D3D12_SHADER_VISIBILITY_ALL));
    cp.push(raw(D3D12_ROOT_PARAMETER_TYPE_UAV,1,D3D12_SHADER_VISIBILITY_ALL));
    cp.push(D3D12_ROOT_PARAMETER1 {
        ParameterType:D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS, ShaderVisibility:D3D12_SHADER_VISIBILITY_ALL,
        Anonymous:D3D12_ROOT_PARAMETER1_0{Constants:D3D12_ROOT_CONSTANTS{
            ShaderRegister:0, RegisterSpace:nm::MESH_EMU_SPACE,Num32BitValues:1}},
    });
    cp.push(raw(D3D12_ROOT_PARAMETER_TYPE_SRV,0,D3D12_SHADER_VISIBILITY_ALL));
    gp.push(raw(D3D12_ROOT_PARAMETER_TYPE_SRV,0,D3D12_SHADER_VISIBILITY_VERTEX));
    let dev=&host.device;
    let (cs_root,_)=root_signature(dev,&cp,&csamp,true,D3D12_ROOT_SIGNATURE_FLAG_NONE).ok()?;
    let (vs_root,_)=root_signature(dev,&gp,&psamp,false,D3D12_ROOT_SIGNATURE_FLAG_NONE).ok()?;
    // SAFETY: both descriptions borrow roots through synchronous creation.
    // Bytecodes are owned by this frame and the selected pixel translation.
    let (cs,raster)=unsafe {
        let c=D3D12_COMPUTE_PIPELINE_STATE_DESC{
            pRootSignature:std::mem::transmute_copy(&cs_root),CS:bytes(&f.dxil),..Default::default()};
        let d=D3D12_GRAPHICS_PIPELINE_STATE_DESC{
            pRootSignature:std::mem::transmute_copy(&vs_root),VS:bytes(&vs),PS:bytes(&fragment.host.dxil),
            BlendState:host_blend(&g.blend,&g.targets), SampleMask:g.sample_mask,
            RasterizerState:g.rasterizer,DepthStencilState:g.depth,
            PrimitiveTopologyType:D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets:g.targets.NumRenderTargets,RTVFormats:g.targets.RTFormats,
            DSVFormat:g.depth_format,SampleDesc:g.samples,..Default::default()};
        (dev.CreateComputePipelineState(&c).ok()?,dev.CreateGraphicsPipelineState(&d).ok()?)
    };
    Some(Route { family,cs,cs_root,raster,vs_root,inputs,output,stream,stride:meta.group_bytes(),indices:meta.max_primitives*3 })
}
#[test]
fn scopes_never_cross() {
    for (m,k) in [("674e860f9713b8ce",Family::Primary),("dbbc6ccc56963935",Family::Partner)] {
        assert_eq!(Family::select(m,"3b8e20bfbc47af72",6),Some(k));
        assert!(Family::select(m,"3b8e20bfbc47af72",1).is_none());
        assert!(Family::select(m,"3b8e20bfbc47af73",6).is_none());
    }
    assert!(Family::select("18bbb989c875c8fb","3b8e20bfbc47af72",6).is_none());
}
