use once_cell::sync::Lazy;
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs::File,
    sync::{Mutex, RwLock},
};
use uuid::Uuid;

#[cfg(not(feature = "individual"))]
use share_lib::config::master::MasterConfig;
use share_lib::{cfg_reader::read_config, data_structure::MailManErr};

#[derive(Debug, Deserialize)]
pub struct AllConfigs {
    pub log_path: String,
    pub log_level: String,
    pub clear_on_start: bool,

    // pub db_str: String,
    pub listen_addr: String,
    pub listen_port: u16,
    pub workers: u16,
    pub allowed_origin_list: Vec<String>,
    pub allowed_methods: Vec<String>,
    pub allowed_headers: Vec<String>,

    pub subsys_uuid: String,

    // individual 模式下无 watchman，主关地址与注册名编译期裁掉
    #[cfg(not(feature = "individual"))]
    pub master: MasterConfig,
    #[cfg(not(feature = "individual"))]
    pub register_name: String,

    pub root: String,
    pub file_size_limit: u64,
}

impl AllConfigs {
    pub fn new() -> Self {
        Self {
            log_path: String::new(),
            log_level: String::new(),
            clear_on_start: false,

            listen_addr: String::new(),
            listen_port: 9001,
            workers: 2,
            allowed_origin_list: vec![],
            // CORS 默认放行方法（覆盖全仓库路由实际用到的方法 + OPTIONS 预检）与请求头（实际只用到这两个）
            allowed_methods: vec![
                "GET".to_string(),
                "POST".to_string(),
                "PATCH".to_string(),
                "DELETE".to_string(),
                "PUT".to_string(),
                "OPTIONS".to_string(),
            ],
            allowed_headers: vec!["Content-Type".to_string(), "Authorization".to_string()],

            subsys_uuid: String::new(),

            #[cfg(not(feature = "individual"))]
            register_name: String::new(),
            #[cfg(not(feature = "individual"))]
            master: MasterConfig::default(),

            // db_str: String::new(),
            root: String::new(),
            file_size_limit: 0,
        }
    }

    pub fn reload(&mut self) -> Result<u8, MailManErr<'static, String>> {
        let config = read_config(
            &mut CONFIG_FILE_HANDLE
                .lock()
                .expect("CAN NOT acquire CONFIG_FILE_HANDLE lock"),
        )?;

        self.log_path = config["log"]["path"]
            .as_str()
            .expect("Config path log:path (string) not found")
            .to_string();
        self.log_level = config["log"]["level"]
            .as_str()
            .expect("Config path log:level (string) not found")
            .to_string();
        self.clear_on_start = config["log"]["clear_on_start"].as_bool().unwrap_or(false);

        self.listen_addr = config["service"]["addr"]
            .as_str()
            .expect("Config path service:addr (string) not found")
            .to_string();
        self.listen_port = config["service"]["port"]
            .as_u64()
            .expect("Config path service:port (u16) not found") as u16;
        self.workers = config["service"]["workers"]
            .as_u64()
            .expect("Config path service:workers (u16) not found") as u16;
        self.allowed_origin_list = match &config["service"]["allowed_origin_list"] {
            Value::Array(vec) => vec
                .iter()
                .filter_map(|item| item.as_str())
                .map(|item| item.to_string())
                .collect(),
            _ => {
                MailManErr::new(
                    500,
                    "Config Missing",
                    Some("Config path service:allowed_origin_list (Array[string]) not found, Using default".to_string()),
                    0,
                );
                vec![
                    "http://localhost:8000".to_string(),
                    "http://127.0.0.1:8000".to_string(),
                ]
            }
        };
        self.allowed_methods = match &config["service"]["allowed_methods"] {
            Value::Array(vec) => vec
                .iter()
                .filter_map(|item| item.as_str())
                .map(|item| item.to_string())
                .collect(),
            _ => {
                MailManErr::new(
                    500,
                    "Config Missing",
                    Some("Config path service:allowed_methods (Array[string]) not found, Using default".to_string()),
                    0,
                );
                vec![
                    "GET".to_string(),
                    "POST".to_string(),
                    "PATCH".to_string(),
                    "DELETE".to_string(),
                    "PUT".to_string(),
                    "OPTIONS".to_string(),
                ]
            }
        };
        self.allowed_headers = match &config["service"]["allowed_headers"] {
            Value::Array(vec) => vec
                .iter()
                .filter_map(|item| item.as_str())
                .map(|item| item.to_string())
                .collect(),
            _ => {
                MailManErr::new(
                    500,
                    "Config Missing",
                    Some("Config path service:allowed_headers (Array[string]) not found, Using default".to_string()),
                    0,
                );
                vec!["Content-Type".to_string(), "Authorization".to_string()]
            }
        };

        let uuid = &Uuid::new_v4().to_string();
        self.subsys_uuid = config["service"]["uuid"]
            .as_str()
            .unwrap_or({
                MailManErr::new(
                    500,
                    "Config Missing",
                    Some(
                        "Config path service:uuid (string-uuid) not found, Using random"
                            .to_string(),
                    ),
                    0,
                );
                uuid
            })
            .to_string();

        // individual 模式下无 watchman，主关注册名与地址配置编译期裁掉
        #[cfg(not(feature = "individual"))]
        {
            self.register_name = config["service"]["register_name"]
                .as_str()
                .expect("Config path service:register_name (string) not found")
                .to_string();

            self.master = MasterConfig::from_value(config.get("master"))?;
        }

        self.root = config["service"]["root"]
            .as_str()
            .expect("Config path service:root (string) not found")
            .to_string();

        self.file_size_limit = match config["service"]["file_size_limit"].as_u64() {
            Some(num) => num,
            None => {
                MailManErr::new(
                    500,
                    "Config Missing",
                    Some("service:file_size_limit (u64) not found, Using unlimit 0"),
                    0,
                );

                0
            }
        };

        Ok(0)
    }
}

pub static CONFIG_FILE_HANDLE: Lazy<Mutex<File>> = Lazy::new(|| {
    let path = std::env::current_dir()
        .expect("Unable to get workspace path")
        .join("file_agent.toml");
    let file = File::open(&path).expect("Unable to open config file");
    Mutex::new(file)
});

pub static GLOBAL_CONFIG: Lazy<RwLock<AllConfigs>> = Lazy::new(|| RwLock::new(AllConfigs::new()));
