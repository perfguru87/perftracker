//! The bodies of the REST API. They are the models of the SDK: the names here are only for the document of the API
use pt_bench_core::models;

macro_rules! dto {
    ($(#[$kind:meta] $name:ident($model:ident);)+) => {
        $(
            #[$kind]
            #[schema(as = $model)]
            #[serde(transparent)]
            pub struct $name(#[schema(inline)] pub models::$model);
        )+
    };
}

dto! {
    #[toolkit_macros::api_dto(response)] VersionDto(VersionInfo);
    #[toolkit_macros::api_dto(response)] CatalogDto(Catalog);
    #[toolkit_macros::api_dto(response)] EnvironmentDto(Environment);
    #[toolkit_macros::api_dto(request)] NoiseRequestDto(NoiseRequest);
    #[toolkit_macros::api_dto(response)] NoiseReportDto(NoiseReport);
    #[toolkit_macros::api_dto(request)] RunSpecDto(RunSpec);
    #[toolkit_macros::api_dto(response)] RunDto(Run);
}
