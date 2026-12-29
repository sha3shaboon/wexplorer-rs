//! Live wallpaper shaders: a small HLSL pixel shader drawn over a texture
//! on the device Direct2D draws with, handed to Direct2D as a bitmap the
//! desktop paints in place of its picture.

use windows::core::{s, Interface, PCSTR};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;

use wex_core::livewall::ShaderInput;

use crate::gfx::Gfx;

const COMMON: &str = include_str!("../../../assets/shaders/common.hlsl");
const MAIN: &str = "\nfloat4 ps_main(VSOut i) : SV_Target { return float4(saturate(shade(i.uv)), 1.0); }\n";

/// The built-in shaders' sources, in the order of `wex_core::livewall::SHADERS`.
pub const SOURCES: [&str; 5] = [
    include_str!("../../../assets/shaders/aurora.hlsl"),
    include_str!("../../../assets/shaders/waves.hlsl"),
    include_str!("../../../assets/shaders/nebula.hlsl"),
    include_str!("../../../assets/shaders/gradient.hlsl"),
    include_str!("../../../assets/shaders/particles.hlsl"),
];

pub struct ShaderWall {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    input: ID3D11Buffer,
    target: Option<Target>,
}

struct Target {
    size: (u32, u32),
    view: ID3D11RenderTargetView,
    bitmap: ID2D1Bitmap1,
}

fn blob_bytes(b: &ID3DBlob) -> &[u8] {
    unsafe { std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()) }
}

fn compile(source: &str, entry: PCSTR, target: PCSTR) -> Result<ID3DBlob, String> {
    let mut code = None;
    let mut errors = None;
    let r = unsafe {
        D3DCompile(
            source.as_ptr() as *const _,
            source.len(),
            s!("wallpaper.hlsl"),
            None,
            None,
            entry,
            target,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    match (r, code) {
        (Ok(()), Some(c)) => Ok(c),
        (r, _) => {
            let msg = errors.map(|e| String::from_utf8_lossy(blob_bytes(&e)).trim().to_owned()).unwrap_or_default();
            Err(format!("{r:?} {msg}"))
        }
    }
}

impl ShaderWall {
    /// The shader `index` of [`SOURCES`], compiled for `gfx`'s device.
    pub fn new(gfx: &Gfx, index: usize) -> Result<ShaderWall, String> {
        let body = SOURCES.get(index).ok_or("no such shader")?;
        let source = format!("{COMMON}\n{body}\n{MAIN}");
        let vs_code = compile(&source, s!("vs_main"), s!("vs_4_0"))?;
        let ps_code = compile(&source, s!("ps_main"), s!("ps_4_0"))?;
        unsafe {
            let mut vs = None;
            gfx.d3d.CreateVertexShader(blob_bytes(&vs_code), None, Some(&mut vs)).map_err(|e| e.to_string())?;
            let mut ps = None;
            gfx.d3d.CreatePixelShader(blob_bytes(&ps_code), None, Some(&mut ps)).map_err(|e| e.to_string())?;
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: std::mem::size_of::<ShaderInput>() as u32,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                ..Default::default()
            };
            let mut input = None;
            gfx.d3d.CreateBuffer(&desc, None, Some(&mut input)).map_err(|e| e.to_string())?;
            Ok(ShaderWall {
                vs: vs.ok_or("no vertex shader")?,
                ps: ps.ok_or("no pixel shader")?,
                input: input.ok_or("no buffer")?,
                target: None,
            })
        }
    }

    fn target(&mut self, gfx: &Gfx, size: (u32, u32)) -> windows::core::Result<&Target> {
        if self.target.as_ref().is_none_or(|t| t.size != size) {
            self.target = None;
            unsafe {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: size.0,
                    Height: size.1,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                    ..Default::default()
                };
                let mut tex = None;
                gfx.d3d.CreateTexture2D(&desc, None, Some(&mut tex))?;
                let tex = tex.ok_or(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
                let mut view = None;
                gfx.d3d.CreateRenderTargetView(&tex, None, Some(&mut view))?;
                let surface: IDXGISurface = tex.cast()?;
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                    ..Default::default()
                };
                let bitmap = gfx.res_ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                self.target =
                    Some(Target { size, view: view.ok_or(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?, bitmap });
            }
        }
        Ok(self.target.as_ref().expect("made above"))
    }

    /// Draw a frame at `size` pixels and return it as a bitmap.
    pub fn render(&mut self, gfx: &Gfx, size: (u32, u32), input: &ShaderInput) -> windows::core::Result<ID2D1Bitmap1> {
        let size = (size.0.clamp(1, 8192), size.1.clamp(1, 8192));
        let (vs, ps, buffer) = (self.vs.clone(), self.ps.clone(), self.input.clone());
        let t = self.target(gfx, size)?;
        unsafe {
            let ctx = gfx.d3d.GetImmediateContext()?;
            ctx.UpdateSubresource(&buffer, 0, None, input as *const ShaderInput as *const _, 0, 0);
            ctx.OMSetRenderTargets(Some(&[Some(t.view.clone())]), None);
            ctx.RSSetViewports(Some(&[D3D11_VIEWPORT {
                TopLeftX: 0.0,
                TopLeftY: 0.0,
                Width: size.0 as f32,
                Height: size.1 as f32,
                MinDepth: 0.0,
                MaxDepth: 1.0,
            }]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&vs, None);
            ctx.PSSetShader(&ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(buffer)]));
            ctx.Draw(3, 0);
            ctx.OMSetRenderTargets(None, None);
        }
        Ok(t.bitmap.clone())
    }
}
