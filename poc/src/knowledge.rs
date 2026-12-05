use rmcp::schemars;
use rmcp::{
    Json, ServerHandler, ServiceExt, handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    schemars::JsonSchema, tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
struct Query {
    source_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub source_id: String,
    pub snapshot_id: String,
    pub locator: String,
    pub title: String,
    pub excerpt: String,
}

#[derive(Clone)]
struct Knowledge {
    tool_router: ToolRouter<Self>,
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Knowledge {}

#[tool_router]
impl Knowledge {
    fn new() -> Self { Self { tool_router: Self::tool_router() } }

    #[tool(name = "read_evidence", description = "Read a synthetic CIS training document for the fixed cis-r30 snapshot.", annotations(read_only_hint = true, destructive_hint = false, open_world_hint = false, idempotent_hint = true))]
    fn read_evidence(&self, Parameters(query): Parameters<Query>) -> Result<Json<Source>, String> {
        if query.source_id != "design" {
            return Err("サンプル資料が見つかりません。".to_string());
        }
        Ok(Json(Source {
            source_id: query.source_id,
            snapshot_id: "cis-r30".into(),
            locator: "入力仕様!B12:F16".into(),
            title: "入力チェック設計書（デモ）".into(),
            excerpt: "顧客コードの必須チェックは CommonValidation を利用する。".into(),
        }))
    }
}

pub async fn serve() -> anyhow::Result<()> {
    let service = Knowledge::new().serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
