//! Minimal effect graph nodes for `CompositionEffectFactory`: the compositor only needs to be
//! told which Direct2D effect it is and what its properties are.
use windows::core::*;
use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectSource_Impl, IGraphicsEffect_Impl};
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::System::WinRT::Graphics::Direct2D::*;

pub enum Value {
    F32(f32),
    Bool(bool),
    U32(u32),
    Many(Vec<f32>),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
pub struct Effect {
    id: GUID,
    values: Vec<Value>,
    source: IGraphicsEffectSource,
    /// For effects of two pictures: both are the same one.
    twice: bool,
}

impl Effect {
    pub fn saturation(source: IGraphicsEffectSource, amount: f32) -> IGraphicsEffect {
        Effect { id: CLSID_D2D1Saturation, values: vec![Value::F32(amount)], source, twice: false }.into()
    }
    /// Turn bright parts down to `top` and leave dark ones as they are, for white text on it:
    /// x becomes x - (1 - top) x².
    pub fn calm(source: IGraphicsEffectSource, top: f32) -> Result<IGraphicsEffect> {
        // It is multiplied with itself. That does the same to the alpha, which is put right after.
        let mix: IGraphicsEffect = Effect { id: CLSID_D2D1ArithmeticComposite, values: vec![Value::Many(vec![top - 1.0, 1.0, 0.0, 0.0]), Value::Bool(false)], source, twice: true }.into();
        // Amplitude, exponent, offset and "leave alone" for each colour and alpha; then clamping.
        let one = |a, o| [Value::F32(a), Value::F32(1.0), Value::F32(o), Value::Bool(false)];
        let values = [(top, 0.0), (top, 0.0), (top, 0.0), (0.0, 1.0)].into_iter().flat_map(|(a, o)| one(a, o)).chain([Value::Bool(true)]).collect();
        Ok(Effect { id: CLSID_D2D1GammaTransfer, values, source: mix.cast()?, twice: false }.into())
    }
    /// Stretch up and down by `k` around the height `y`.
    pub fn stretch(source: IGraphicsEffectSource, k: f32, y: f32) -> IGraphicsEffect {
        // Interpolation (linear), border (hard), the matrix, sharpness.
        Effect { id: CLSID_D2D12DAffineTransform, values: vec![Value::U32(1), Value::U32(1), Value::Many(vec![1.0, 0.0, 0.0, k, 0.0, y * (1.0 - k)]), Value::F32(0.0)], source, twice: false }.into()
    }
    /// Enlarge by `k` around a point.
    pub fn enlarge(source: IGraphicsEffectSource, k: f32, x: f32, y: f32) -> IGraphicsEffect {
        Effect { id: CLSID_D2D12DAffineTransform, values: vec![Value::U32(1), Value::U32(1), Value::Many(vec![k, 0.0, 0.0, k, x * (1.0 - k), y * (1.0 - k)]), Value::F32(0.0)], source, twice: false }.into()
    }
    pub fn blur(source: IGraphicsEffectSource, sigma: f32) -> IGraphicsEffect {
        // Deviation, optimisation (balanced), border (hard: no transparent edge creeping in).
        Effect { id: CLSID_D2D1GaussianBlur, values: vec![Value::F32(sigma), Value::U32(1), Value::U32(1)], source, twice: false }.into()
    }
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }
    fn SetName(&self, _: &HSTRING) -> Result<()> {
        Ok(())
    }
}
impl IGraphicsEffectSource_Impl for Effect_Impl {}
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }
    fn GetNamedPropertyMapping(&self, _: &PCWSTR, _: *mut u32, _: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING) -> Result<()> {
        Err(E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.values.len() as u32)
    }
    fn GetProperty(&self, i: u32) -> Result<IPropertyValue> {
        match self.values.get(i as usize) {
            Some(Value::F32(v)) => PropertyValue::CreateSingle(*v)?.cast(),
            Some(Value::Bool(v)) => PropertyValue::CreateBoolean(*v)?.cast(),
            Some(Value::U32(v)) => PropertyValue::CreateUInt32(*v)?.cast(),
            Some(Value::Many(v)) => PropertyValue::CreateSingleArray(v)?.cast(),
            None => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, _: u32) -> Result<IGraphicsEffectSource> {
        Ok(self.source.clone())
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(if self.twice { 2 } else { 1 })
    }
}
