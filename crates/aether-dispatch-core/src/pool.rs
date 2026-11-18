pub const DEFAULT_POOL_WINDOW_SIZE: u32 = 16;
pub const DEFAULT_POOL_PAGE_SIZE: u32 = 64;
pub const DEFAULT_POOL_MAX_SCAN: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PoolWindowConfig {
    pub window_size: u32,
    pub page_size: u32,
    pub max_scan: u32,
}

impl Default for PoolWindowConfig {
    fn default() -> Self {
        Self {
            window_size: DEFAULT_POOL_WINDOW_SIZE,
            page_size: DEFAULT_POOL_PAGE_SIZE,
            max_scan: DEFAULT_POOL_MAX_SCAN,
        }
    }
}

impl PoolWindowConfig {
    pub fn normalized(self) -> Self {
        let page_size = self.page_size.max(1);
        let window_size = self.window_size.max(1).min(page_size);
        let max_scan = self.max_scan.max(window_size);
        Self {
            window_size,
            page_size,
            max_scan,
        }
    }
}
