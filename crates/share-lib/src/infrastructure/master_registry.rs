//! 子系统向 master（watchman）刷新注册信息的编排流程
//!
//! 1. GET  `{base_url}/subsystem_control/all_subsystem?subsys_name=xxx` 查询自身 id；
//! 2. POST `{base_url}/subsystem_control/update_subsystem` 回写 id / subsys_name / token。

use crate::config::master::MasterConfig;
use crate::data_structure::MailManErr;
use crate::infrastructure::http_client;

pub fn refresh_master_registration(
    master_base_url: &str,
    subsys_name: &str,
    token: &str,
) -> Result<String, MailManErr<'static, String>> {
    refresh_master_registration_at(master_base_url, subsys_name, token, true)
}

pub fn refresh_master_registration_with_config(
    master: &MasterConfig,
    subsys_name: &str,
    token: &str,
) -> Result<String, MailManErr<'static, String>> {
    refresh_master_registration_at(&master.base_url(), subsys_name, token, master.trust_ca)
}

fn refresh_master_registration_at(
    master_base_url: &str,
    subsys_name: &str,
    token: &str,
    trust_ca: bool,
) -> Result<String, MailManErr<'static, String>> {
    let query_url =
        format!("{master_base_url}/subsystem_control/all_subsystem?subsys_name={subsys_name}");
    let id_res_body = http_client::get_with_tls(&query_url, &[], &[], trust_ca)?;

    let json_value: serde_json::Value = serde_json::from_str(&id_res_body).map_err(|e| {
        MailManErr::new(
            500,
            "Infrastructure: master registry",
            Some(format!("解析 {query_url} 响应体为 JSON 失败: {e}")),
            1,
        )
    })?;
    let this_id = json_value["data"][0]["id"].clone();

    let req_json = serde_json::json!({
        "id": this_id,
        "subsys_name": subsys_name,
        "token": token,
    });

    http_client::post_json_with_tls(
        &format!("{master_base_url}/subsystem_control/update_subsystem"),
        &[("Connection".to_string(), "close".to_string())],
        &[],
        &req_json,
        trust_ca,
    )
}
