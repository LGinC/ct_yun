use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct History {
    #[serde(deserialize_with = "Option::deserialize")]
    pub(crate) last_attempt: Option<NaiveDate>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub(crate) last_success: Option<NaiveDate>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub(crate) pending: Option<Value>,
}

impl History {
    pub(crate) fn validate(&self) -> Result<()> {
        let attempt = self.last_attempt.context("兑换记录缺少提交日期")?;
        if let Some(success) = self.last_success {
            ensure!(
                success < attempt || (success == attempt && self.pending.is_none()),
                "兑换记录日期不一致"
            );
        }
        if let Some(order) = &self.pending {
            validate_pending(order)?;
        }
        Ok(())
    }
}

fn validate_pending(order: &Value) -> Result<()> {
    let items = order["sku"]
        .as_array()
        .filter(|items| !items.is_empty())
        .context("待确认兑换订单无效")?;
    let points = order["points"]
        .as_u64()
        .filter(|points| *points > 0)
        .context("待确认兑换订单积分无效")?;
    ensure!(
        order["busiChannel"] == "010"
            && order["orderType"] == 1
            && order["pointType"] == 1
            && points % items.len() as u64 == 0,
        "待确认兑换订单无效"
    );
    let first = &items[0];
    for (index, item) in items.iter().enumerate() {
        let attrs = item["attrs"]
            .as_array()
            .filter(|attrs| attrs.len() == 1)
            .context("待确认兑换订单目标无效")?;
        ensure!(
            item["execSort"].as_u64() == Some(index as u64 + 1)
                && item["prodId"].as_u64().is_some_and(|id| id > 0)
                && item["prodId"] == first["prodId"]
                && item["prodType"]
                    .as_str()
                    .is_some_and(|kind| !kind.trim().is_empty())
                && item["prodType"] == first["prodType"]
                && attrs[0]["attrKey"] == "bindDesktopId"
                && attrs[0]["attrVal"].as_u64().is_some_and(|id| id > 0)
                && item["attrs"] == first["attrs"],
            "待确认兑换订单商品无效"
        );
    }
    Ok(())
}
