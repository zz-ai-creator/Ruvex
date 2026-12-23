//! Supply the resolved decimal digits independently of ICU symbol fallback.
use icu_decimal::provider::{
    Baked, DecimalCompactLongV1, DecimalCompactShortV1, DecimalDigitsV1, DecimalSymbolsV1,
};
use icu_provider::prelude::*;

pub(super) struct Data(pub &'static [char; 10]);

impl DataProvider<DecimalDigitsV1> for Data {
    fn load(&self, _: DataRequest) -> Result<DataResponse<DecimalDigitsV1>, DataError> {
        Ok(DataResponse {
            metadata: Default::default(),
            payload: DataPayload::from_static_ref(self.0),
        })
    }
}

macro_rules! forward {
    ($marker:ty,$provider:expr) => {
        impl DataProvider<$marker> for Data {
            fn load(&self, req: DataRequest) -> Result<DataResponse<$marker>, DataError> {
                $provider.load(req)
            }
        }
    };
}
forward!(DecimalSymbolsV1, Baked);
forward!(DecimalCompactShortV1, Baked);
forward!(DecimalCompactLongV1, Baked);
forward!(
    icu_plurals::provider::PluralsCardinalV1,
    icu_plurals::provider::Baked
);
