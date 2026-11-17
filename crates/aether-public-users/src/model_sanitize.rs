//! The "what a non-admin may see of a catalogue model" projections.
//!
//! A model's `config` is narrowed to the fields a user may see, its tiered pricing
//! to non-negative finite numbers, and its capabilities to the string array.
//!
//! The only other reader is `aether-public-catalog`'s `catalog_helpers` test module, which
//! imports these three projections from here; the app has no copy left. This is what
//! `build_users_me_available_model_payload`'s `hide_mapping_config` branch calls.

pub fn sanitize_public_model_config_for_user(
    config: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    let config = config?;
    let object = config.as_object()?;
    let mut public = serde_json::Map::new();

    if let Some(description) = object
        .get("description")
        .and_then(serde_json::Value::as_str)
    {
        public.insert(
            "description".to_string(),
            serde_json::Value::String(description.to_string()),
        );
    }
    for key in [
        "streaming",
        "image_generation",
        "vision",
        "function_calling",
        "extended_thinking",
        "embedding",
        "rerank",
    ] {
        if let Some(value) = object.get(key).and_then(serde_json::Value::as_bool) {
            public.insert(key.to_string(), serde_json::Value::Bool(value));
        }
    }
    for key in ["model_type", "type"] {
        if let Some(value) = object.get(key).and_then(serde_json::Value::as_str) {
            public.insert(
                key.to_string(),
                serde_json::Value::String(value.to_string()),
            );
        }
    }
    for key in ["api_formats", "capabilities", "supported_capabilities"] {
        if let Some(values) = public_string_array(object.get(key)) {
            public.insert(key.to_string(), serde_json::Value::Array(values));
        }
    }
    (!public.is_empty()).then(|| serde_json::Value::Object(public))
}

pub fn sanitize_public_model_capabilities(
    capabilities: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    public_string_array(capabilities.as_ref()).map(serde_json::Value::Array)
}

pub fn sanitize_public_tiered_pricing(
    pricing: Option<serde_json::Value>,
) -> Option<serde_json::Value> {
    let pricing = pricing?.as_object()?.clone();
    let mut public = serde_json::Map::new();

    if let Some(tiers) = pricing.get("tiers").and_then(serde_json::Value::as_array) {
        let tiers = tiers
            .iter()
            .filter_map(public_pricing_tier)
            .collect::<Vec<_>>();
        if !tiers.is_empty() {
            public.insert("tiers".to_string(), serde_json::Value::Array(tiers));
        }
    }
    copy_public_price(&pricing, &mut public, "image_output_price_default", false);
    copy_public_price_matrix(&pricing, &mut public, "image_output_prices");
    copy_public_price_ranges(&pricing, &mut public, "image_output_price_ranges");

    if let Some(processing_tiers) = pricing
        .get("processing_tiers")
        .and_then(serde_json::Value::as_object)
    {
        let processing_tiers = processing_tiers
            .iter()
            .filter_map(|(name, pricing)| {
                let mut pricing_without_nested_tiers = pricing.as_object()?.clone();
                pricing_without_nested_tiers.remove("processing_tiers");
                let mut sanitized = sanitize_public_tiered_pricing(Some(
                    serde_json::Value::Object(pricing_without_nested_tiers),
                ))
                .unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
                let sanitized = sanitized.as_object_mut()?;
                if let Some(multiplier) = pricing
                    .get("price_multiplier")
                    .and_then(nonnegative_finite_number)
                {
                    sanitized.insert("price_multiplier".to_string(), multiplier);
                }
                (!sanitized.is_empty())
                    .then(|| (name.clone(), serde_json::Value::Object(sanitized.clone())))
            })
            .collect::<serde_json::Map<_, _>>();
        if !processing_tiers.is_empty() {
            public.insert(
                "processing_tiers".to_string(),
                serde_json::Value::Object(processing_tiers),
            );
        }
    }

    (!public.is_empty()).then(|| serde_json::Value::Object(public))
}

fn public_string_array(value: Option<&serde_json::Value>) -> Option<Vec<serde_json::Value>> {
    let values = value?.as_array()?;
    let values = values
        .iter()
        .filter_map(serde_json::Value::as_str)
        .map(|value| serde_json::Value::String(value.to_string()))
        .collect::<Vec<_>>();
    (!values.is_empty()).then_some(values)
}

fn public_pricing_tier(value: &serde_json::Value) -> Option<serde_json::Value> {
    let value = value.as_object()?;
    let mut public = serde_json::Map::new();
    match value.get("up_to") {
        Some(serde_json::Value::Null) => {
            public.insert("up_to".to_string(), serde_json::Value::Null);
        }
        Some(value) => {
            public.insert("up_to".to_string(), nonnegative_integer_number(value)?);
        }
        None => return None,
    }
    for key in [
        "input_price_per_1m",
        "output_price_per_1m",
        "cache_creation_price_per_1m",
        "cache_read_price_per_1m",
    ] {
        copy_public_price(value, &mut public, key, false);
    }
    if let Some(cache_ttl_pricing) = value
        .get("cache_ttl_pricing")
        .and_then(serde_json::Value::as_array)
    {
        let cache_ttl_pricing = cache_ttl_pricing
            .iter()
            .filter_map(public_cache_ttl_price)
            .collect::<Vec<_>>();
        if !cache_ttl_pricing.is_empty() {
            public.insert(
                "cache_ttl_pricing".to_string(),
                serde_json::Value::Array(cache_ttl_pricing),
            );
        }
    }
    Some(serde_json::Value::Object(public))
}

fn public_cache_ttl_price(value: &serde_json::Value) -> Option<serde_json::Value> {
    let value = value.as_object()?;
    let mut public = serde_json::Map::new();
    public.insert(
        "ttl_minutes".to_string(),
        nonnegative_integer_number(value.get("ttl_minutes")?)?,
    );
    for key in ["cache_creation_price_per_1m", "cache_read_price_per_1m"] {
        copy_public_price(value, &mut public, key, false);
    }
    Some(serde_json::Value::Object(public))
}

fn copy_public_price(
    source: &serde_json::Map<String, serde_json::Value>,
    target: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    allow_null: bool,
) {
    match source.get(key) {
        Some(serde_json::Value::Null) if allow_null => {
            target.insert(key.to_string(), serde_json::Value::Null);
        }
        Some(value) => {
            if let Some(value) = nonnegative_finite_number(value) {
                target.insert(key.to_string(), value);
            }
        }
        None => {}
    }
}

fn copy_public_price_matrix(
    source: &serde_json::Map<String, serde_json::Value>,
    target: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) {
    let Some(matrix) = source.get(key).and_then(serde_json::Value::as_object) else {
        return;
    };
    let matrix = matrix
        .iter()
        .filter_map(|(size, prices)| {
            let prices = prices.as_object()?;
            let prices = prices
                .iter()
                .filter_map(|(quality, price)| {
                    nonnegative_finite_number(price).map(|price| (quality.clone(), price))
                })
                .collect::<serde_json::Map<_, _>>();
            (!prices.is_empty()).then(|| (size.clone(), serde_json::Value::Object(prices)))
        })
        .collect::<serde_json::Map<_, _>>();
    if !matrix.is_empty() {
        target.insert(key.to_string(), serde_json::Value::Object(matrix));
    }
}

fn copy_public_price_ranges(
    source: &serde_json::Map<String, serde_json::Value>,
    target: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) {
    let Some(ranges) = source.get(key).and_then(serde_json::Value::as_array) else {
        return;
    };
    let ranges = ranges
        .iter()
        .filter_map(|range| {
            let range = range.as_object()?;
            let mut public = serde_json::Map::new();
            match range.get("up_to_pixels") {
                Some(serde_json::Value::Null) => {
                    public.insert("up_to_pixels".to_string(), serde_json::Value::Null);
                }
                Some(value) => {
                    public.insert(
                        "up_to_pixels".to_string(),
                        nonnegative_integer_number(value)?,
                    );
                }
                None => return None,
            }
            if let Some(label) = range.get("label").and_then(serde_json::Value::as_str) {
                public.insert(
                    "label".to_string(),
                    serde_json::Value::String(label.to_string()),
                );
            }
            let prices = range.get("prices")?.as_object()?;
            let prices = prices
                .iter()
                .filter_map(|(quality, price)| {
                    nonnegative_finite_number(price).map(|price| (quality.clone(), price))
                })
                .collect::<serde_json::Map<_, _>>();
            if prices.is_empty() {
                return None;
            }
            public.insert("prices".to_string(), serde_json::Value::Object(prices));
            Some(serde_json::Value::Object(public))
        })
        .collect::<Vec<_>>();
    if !ranges.is_empty() {
        target.insert(key.to_string(), serde_json::Value::Array(ranges));
    }
}

fn nonnegative_integer_number(value: &serde_json::Value) -> Option<serde_json::Value> {
    value
        .as_u64()
        .map(serde_json::Number::from)
        .map(serde_json::Value::Number)
}

fn nonnegative_finite_number(value: &serde_json::Value) -> Option<serde_json::Value> {
    value
        .as_f64()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .and_then(serde_json::Number::from_f64)
        .map(serde_json::Value::Number)
}
