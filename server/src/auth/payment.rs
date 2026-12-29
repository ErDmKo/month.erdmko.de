use serde::{Deserialize, Serialize};
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use super::error::{AuthError, AuthResult};
use super::service::{normalize_tx_hash, normalize_wallet_address};
use super::{DEFAULT_ACCESS_DURATION_SECS, RECIPIENT_WALLET_ADDRESS};

pub const DEFAULT_ETH_CHAIN_ID: u64 = 1;
pub const DEFAULT_ETH_RPC_URL: &str = "https://ethereum-rpc.publicnode.com";
/// Default minimum transfer: 0.001 ETH (10^15 wei).
pub const DEFAULT_MIN_PAYMENT_WEI: u128 = 1_000_000_000_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentConfig {
    pub chain_id: u64,
    pub rpc_url: String,
    pub recipient_address: String,
    pub min_payment_wei: u128,
    pub access_duration_secs: i64,
}

impl Default for PaymentConfig {
    fn default() -> Self {
        Self {
            chain_id: DEFAULT_ETH_CHAIN_ID,
            rpc_url: DEFAULT_ETH_RPC_URL.to_string(),
            recipient_address: RECIPIENT_WALLET_ADDRESS.to_string(),
            min_payment_wei: DEFAULT_MIN_PAYMENT_WEI,
            access_duration_secs: DEFAULT_ACCESS_DURATION_SECS,
        }
    }
}

impl PaymentConfig {
    pub fn from_env() -> Self {
        let chain_id = std::env::var("ETH_CHAIN_ID")
            .ok()
            .and_then(|raw| {
                let trimmed = raw.trim();
                if trimmed.starts_with("0x") || trimmed.starts_with("0X") {
                    parse_hex_wei(trimmed)
                        .ok()
                        .and_then(|v| u64::try_from(v).ok())
                } else {
                    trimmed.parse::<u64>().ok()
                }
            })
            .filter(|&cid| cid > 0)
            .unwrap_or(DEFAULT_ETH_CHAIN_ID);

        let rpc_url = std::env::var("ETH_RPC_URL")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_ETH_RPC_URL.to_string());

        let recipient_address = std::env::var("PAYMENT_RECIPIENT_ADDRESS")
            .ok()
            .and_then(|raw| normalize_wallet_address(&raw).ok())
            .unwrap_or_else(|| RECIPIENT_WALLET_ADDRESS.to_string());

        let min_payment_wei = std::env::var("MIN_PAYMENT_WEI")
            .ok()
            .and_then(|raw| {
                let trimmed = raw.trim();
                if trimmed.starts_with("0x") || trimmed.starts_with("0X") {
                    parse_hex_wei(trimmed).ok()
                } else {
                    trimmed.parse::<u128>().ok()
                }
            })
            .unwrap_or(DEFAULT_MIN_PAYMENT_WEI);

        let access_duration_secs = std::env::var("ACCESS_DURATION_SECS")
            .ok()
            .and_then(|raw| raw.trim().parse::<i64>().ok())
            .filter(|&d| d > 0)
            .unwrap_or(DEFAULT_ACCESS_DURATION_SECS);

        Self {
            chain_id,
            rpc_url,
            recipient_address,
            min_payment_wei,
            access_duration_secs,
        }
    }

    pub fn min_payment_wei_hex(&self) -> String {
        format!("0x{:x}", self.min_payment_wei)
    }

    pub fn chain_name(&self) -> String {
        match self.chain_id {
            1 => "Ethereum Mainnet".to_string(),
            11_155_111 => "Sepolia Testnet".to_string(),
            31_337 => "Local Devnet (Chain 31337)".to_string(),
            other => format!("Chain {other}"),
        }
    }

    pub fn min_payment_eth_amount(&self) -> String {
        const WEI_PER_ETH: u128 = 1_000_000_000_000_000_000;
        let whole = self.min_payment_wei / WEI_PER_ETH;
        let rem = self.min_payment_wei % WEI_PER_ETH;
        if rem == 0 {
            return whole.to_string();
        }
        let frac = format!("{rem:018}");
        let trimmed = frac.trim_end_matches('0');
        format!("{whole}.{trimmed}")
    }

    pub fn min_payment_eth_display(&self) -> String {
        format!("{} ETH", self.min_payment_eth_amount())
    }

    pub fn access_duration_display(&self) -> String {
        const SECS_PER_YEAR: i64 = 365 * 86_400;
        let secs = self.access_duration_secs.max(0);
        if secs > 0 && secs % SECS_PER_YEAR == 0 {
            let years = secs / SECS_PER_YEAR;
            return if years == 1 {
                "1 year".to_string()
            } else {
                format!("{years} years")
            };
        }
        if secs > 0 && secs % 86_400 == 0 {
            let days = secs / 86_400;
            return if days == 1 {
                "1 day".to_string()
            } else {
                format!("{days} days")
            };
        }
        if secs > 0 && secs % 3_600 == 0 {
            let hours = secs / 3_600;
            return if hours == 1 {
                "1 hour".to_string()
            } else {
                format!("{hours} hours")
            };
        }
        if secs > 0 && secs % 60 == 0 {
            let mins = secs / 60;
            return if mins == 1 {
                "1 minute".to_string()
            } else {
                format!("{mins} minutes")
            };
        }
        if secs == 1 {
            "1 second".to_string()
        } else {
            format!("{secs} seconds")
        }
    }

    pub fn to_proto(&self) -> crate::generated::chat::AuthPaymentConfig {
        crate::generated::chat::AuthPaymentConfig {
            chain_id: self.chain_id,
            recipient_address: self.recipient_address.clone(),
            min_payment_wei: self.min_payment_wei_hex(),
            access_duration_secs: self.access_duration_secs,
            chain_name: self.chain_name(),
            min_payment_display: self.min_payment_eth_display(),
            access_duration_display: self.access_duration_display(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcTransaction {
    pub hash: Option<String>,
    pub from: String,
    pub to: Option<String>,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RpcTransactionReceipt {
    pub status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedPayment {
    pub tx_hash: String,
    pub from_wallet: String,
    pub to_wallet: String,
    pub amount_wei: u128,
    pub access_duration_secs: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaymentVerificationError {
    /// Transaction is not yet visible on the RPC node or has no mined receipt yet (retryable).
    Pending(String),
    /// Transaction was mined with status 0x0 (terminal failure for this tx_hash).
    Reverted(String),
    /// Transaction hash is malformed, sender/recipient does not match, or value is below minimum (terminal failure).
    InvalidTransaction(String),
    /// RPC transport or JSON-RPC protocol error.
    Internal { message: String, details: String },
}

impl PaymentVerificationError {
    pub fn pending(message: impl Into<String>) -> Self {
        Self::Pending(message.into())
    }

    pub fn reverted(message: impl Into<String>) -> Self {
        Self::Reverted(message.into())
    }

    pub fn invalid_transaction(message: impl Into<String>) -> Self {
        Self::InvalidTransaction(message.into())
    }

    pub fn internal(message: impl Into<String>, details: impl Into<String>) -> Self {
        Self::Internal {
            message: message.into(),
            details: details.into(),
        }
    }
}

pub type PaymentVerifyResult<T> = Result<T, PaymentVerificationError>;

/// Parse a `0x`-prefixed hexadecimal quantity (such as `tx.value` or `receipt.status`) into `u128`.
pub fn parse_hex_wei(raw: &str) -> AuthResult<u128> {
    let trimmed = raw.trim();
    let hex_digits = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .ok_or_else(|| AuthError::validation("hex quantity must start with 0x"))?;

    if hex_digits.is_empty() {
        return Err(AuthError::validation("hex quantity cannot be empty"));
    }
    let stripped = hex_digits.trim_start_matches('0');
    if stripped.is_empty() {
        return Ok(0);
    }
    u128::from_str_radix(stripped, 16)
        .map_err(|_| AuthError::validation("invalid hex quantity or overflow"))
}

/// Validate that the RPC endpoint's `eth_chainId` response matches the expected chain ID.
pub fn validate_rpc_chain_id(
    raw_chain_id: Option<&str>,
    expected_chain_id: u64,
) -> PaymentVerifyResult<u64> {
    let Some(raw) = raw_chain_id else {
        return Err(PaymentVerificationError::internal(
            "ETH JSON-RPC response did not include eth_chainId.",
            format!("expected_chain_id={expected_chain_id}"),
        ));
    };
    let parsed_u128 = parse_hex_wei(raw).map_err(|err| {
        PaymentVerificationError::internal(
            "Malformed eth_chainId quantity from RPC.",
            format!("raw={raw} err={}", err.message()),
        )
    })?;
    let rpc_chain_id = u64::try_from(parsed_u128).map_err(|_| {
        PaymentVerificationError::internal("RPC eth_chainId overflows u64.", format!("raw={raw}"))
    })?;
    if rpc_chain_id == 0 || rpc_chain_id != expected_chain_id {
        return Err(PaymentVerificationError::internal(
            "ETH JSON-RPC chain ID does not match configured payment network.",
            format!("expected_chain_id={expected_chain_id} rpc_chain_id={rpc_chain_id}"),
        ));
    }
    Ok(rpc_chain_id)
}

/// Validate RPC transaction + receipt data against the expected sender, configured recipient,
/// minimum payment amount in wei, and confirmed `0x1` receipt status.
pub fn validate_rpc_payment(
    raw_tx_hash: &str,
    expected_sender_wallet: &str,
    config: &PaymentConfig,
    tx: Option<&RpcTransaction>,
    receipt: Option<&RpcTransactionReceipt>,
) -> PaymentVerifyResult<VerifiedPayment> {
    let tx_hash = normalize_tx_hash(raw_tx_hash)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
    let expected_sender = normalize_wallet_address(expected_sender_wallet)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
    let expected_recipient = normalize_wallet_address(&config.recipient_address)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;

    let Some(tx) = tx else {
        return Err(PaymentVerificationError::pending(
            "Payment transaction was not found on the network.",
        ));
    };

    let Some(raw_to) = tx.to.as_deref() else {
        return Err(PaymentVerificationError::invalid_transaction(
            "Payment transaction has no recipient address.",
        ));
    };
    let to_wallet = normalize_wallet_address(raw_to)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
    if to_wallet != expected_recipient {
        return Err(PaymentVerificationError::invalid_transaction(
            "Transaction recipient does not match the project payment wallet.",
        ));
    }

    let from_wallet = normalize_wallet_address(&tx.from)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
    if from_wallet != expected_sender {
        return Err(PaymentVerificationError::invalid_transaction(
            "Transaction sender does not match the authenticated wallet.",
        ));
    }

    let amount_wei = parse_hex_wei(&tx.value)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
    if amount_wei < config.min_payment_wei {
        return Err(PaymentVerificationError::invalid_transaction(
            "Transaction value is below the minimum required payment.",
        ));
    }

    let Some(receipt) = receipt else {
        return Err(PaymentVerificationError::pending(
            "Payment transaction is still pending confirmation.",
        ));
    };

    let Some(status_raw) = receipt.status.as_deref() else {
        return Err(PaymentVerificationError::pending(
            "Payment transaction is still pending confirmation.",
        ));
    };
    let status_val = parse_hex_wei(status_raw)
        .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
    if status_val != 1 {
        return Err(PaymentVerificationError::reverted(
            "Payment transaction failed or reverted onchain.",
        ));
    }

    Ok(VerifiedPayment {
        tx_hash,
        from_wallet,
        to_wallet,
        amount_wei,
        access_duration_secs: config.access_duration_secs,
    })
}

pub trait PaymentVerifier: Send + Sync {
    fn verify_payment<'a>(
        &'a self,
        tx_hash: &'a str,
        expected_sender_wallet: &'a str,
    ) -> Pin<Box<dyn Future<Output = PaymentVerifyResult<VerifiedPayment>> + 'a>>;
}

#[derive(Debug, Clone)]
pub struct RpcPaymentVerifier {
    pub config: PaymentConfig,
}

impl RpcPaymentVerifier {
    pub fn new(config: PaymentConfig) -> Self {
        Self { config }
    }

    pub fn from_env() -> Self {
        Self::new(PaymentConfig::from_env())
    }
}

#[derive(Serialize)]
struct JsonRpcRequest<'a> {
    jsonrpc: &'static str,
    id: u64,
    method: &'static str,
    params: &'a [&'a str],
}

#[derive(Deserialize)]
struct JsonRpcResponse {
    id: u64,
    result: Option<serde_json::Value>,
    error: Option<serde_json::Value>,
}

impl PaymentVerifier for RpcPaymentVerifier {
    fn verify_payment<'a>(
        &'a self,
        raw_tx_hash: &'a str,
        expected_sender_wallet: &'a str,
    ) -> Pin<Box<dyn Future<Output = PaymentVerifyResult<VerifiedPayment>> + 'a>> {
        Box::pin(async move {
            let tx_hash = normalize_tx_hash(raw_tx_hash)
                .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;
            let expected_sender = normalize_wallet_address(expected_sender_wallet)
                .map_err(|err| PaymentVerificationError::invalid_transaction(err.message()))?;

            let tx_params = [tx_hash.as_str()];
            let empty_params: [&str; 0] = [];
            let batch_payload = [
                JsonRpcRequest {
                    jsonrpc: "2.0",
                    id: 1,
                    method: "eth_getTransactionByHash",
                    params: &tx_params,
                },
                JsonRpcRequest {
                    jsonrpc: "2.0",
                    id: 2,
                    method: "eth_getTransactionReceipt",
                    params: &tx_params,
                },
                JsonRpcRequest {
                    jsonrpc: "2.0",
                    id: 3,
                    method: "eth_chainId",
                    params: &empty_params,
                },
            ];

            let client = awc::Client::builder()
                .timeout(Duration::from_secs(10))
                .finish();

            let mut response = client
                .post(&self.config.rpc_url)
                .insert_header(("Content-Type", "application/json"))
                .send_json(&batch_payload)
                .await
                .map_err(|err| {
                    PaymentVerificationError::internal(
                        "Failed to reach ETH JSON-RPC endpoint.",
                        format!("{err:?}"),
                    )
                })?;

            if !response.status().is_success() {
                return Err(PaymentVerificationError::internal(
                    "ETH JSON-RPC returned non-success HTTP status.",
                    format!("status={}", response.status()),
                ));
            }

            let body_bytes = response.body().await.map_err(|err| {
                PaymentVerificationError::internal(
                    "Failed to read ETH JSON-RPC response body.",
                    format!("{err:?}"),
                )
            })?;

            let rpc_items: Vec<JsonRpcResponse> =
                serde_json::from_slice(&body_bytes).map_err(|err| {
                    PaymentVerificationError::internal(
                        "Failed to parse ETH JSON-RPC response.",
                        format!("{err:?}"),
                    )
                })?;

            let mut tx: Option<RpcTransaction> = None;
            let mut receipt: Option<RpcTransactionReceipt> = None;
            let mut rpc_chain_id: Option<String> = None;

            for item in rpc_items {
                if let Some(rpc_err) = item.error {
                    return Err(PaymentVerificationError::internal(
                        "ETH JSON-RPC returned an error.",
                        rpc_err.to_string(),
                    ));
                }
                match item.id {
                    1 => {
                        if let Some(val) = item.result {
                            if !val.is_null() {
                                tx = Some(serde_json::from_value(val).map_err(|err| {
                                    PaymentVerificationError::internal(
                                        "Malformed transaction object from RPC.",
                                        format!("{err:?}"),
                                    )
                                })?);
                            }
                        }
                    }
                    2 => {
                        if let Some(val) = item.result {
                            if !val.is_null() {
                                receipt = Some(serde_json::from_value(val).map_err(|err| {
                                    PaymentVerificationError::internal(
                                        "Malformed transaction receipt from RPC.",
                                        format!("{err:?}"),
                                    )
                                })?);
                            }
                        }
                    }
                    3 => {
                        if let Some(val) = item.result {
                            if !val.is_null() {
                                rpc_chain_id =
                                    Some(serde_json::from_value(val).map_err(|err| {
                                        PaymentVerificationError::internal(
                                            "Malformed eth_chainId from RPC.",
                                            format!("{err:?}"),
                                        )
                                    })?);
                            }
                        }
                    }
                    _ => {}
                }
            }

            validate_rpc_chain_id(rpc_chain_id.as_deref(), self.config.chain_id)?;

            validate_rpc_payment(
                &tx_hash,
                &expected_sender,
                &self.config,
                tx.as_ref(),
                receipt.as_ref(),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE_WALLET: &str = "0x7e5f4552091a69125d5dfcb7b8c2659029395bdf";
    const BOB_WALLET: &str = "0x1111111111111111111111111111111111111111";
    const VALID_TX_HASH: &str =
        "0xabcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789";

    fn sample_config() -> PaymentConfig {
        PaymentConfig {
            chain_id: DEFAULT_ETH_CHAIN_ID,
            rpc_url: "http://127.0.0.1:8545".to_string(),
            recipient_address: RECIPIENT_WALLET_ADDRESS.to_string(),
            min_payment_wei: 1_000_000_000_000_000, // 0.001 ETH = 0x38d7ea4c68000
            access_duration_secs: DEFAULT_ACCESS_DURATION_SECS,
        }
    }

    fn valid_tx() -> RpcTransaction {
        RpcTransaction {
            hash: Some(VALID_TX_HASH.to_string()),
            from: ALICE_WALLET.to_string(),
            to: Some("0xEFF121F128e0e64C0E64AE8Eb6eB042a0E5Aa81c".to_string()),
            value: "0x38d7ea4c68000".to_string(), // 1_000_000_000_000_000 wei
        }
    }

    fn valid_receipt() -> RpcTransactionReceipt {
        RpcTransactionReceipt {
            status: Some("0x1".to_string()),
        }
    }

    #[test]
    fn parses_hex_wei_quantities() {
        assert_eq!(parse_hex_wei("0x0").unwrap(), 0);
        assert_eq!(parse_hex_wei("0x0000").unwrap(), 0);
        assert_eq!(parse_hex_wei("0x1").unwrap(), 1);
        assert_eq!(
            parse_hex_wei("0x38d7ea4c68000").unwrap(),
            1_000_000_000_000_000
        );
        assert!(parse_hex_wei("1234").is_err(), "missing 0x must fail");
        assert!(parse_hex_wei("0x").is_err(), "empty hex must fail");
        assert!(parse_hex_wei("0xZZ").is_err(), "non-hex must fail");
    }

    #[test]
    fn validates_confirmed_direct_eth_payment() {
        let cfg = sample_config();
        let tx = valid_tx();
        let receipt = valid_receipt();

        let verified =
            validate_rpc_payment(VALID_TX_HASH, ALICE_WALLET, &cfg, Some(&tx), Some(&receipt))
                .expect("valid payment should succeed");

        assert_eq!(verified.tx_hash, VALID_TX_HASH);
        assert_eq!(verified.from_wallet, ALICE_WALLET);
        assert_eq!(verified.to_wallet, RECIPIENT_WALLET_ADDRESS);
        assert_eq!(verified.amount_wei, 1_000_000_000_000_000);
    }

    #[test]
    fn rejects_pending_reverted_wrong_recipient_wrong_sender_or_underpaid_tx() {
        let cfg = sample_config();
        let tx = valid_tx();
        let receipt = valid_receipt();

        // 1. Missing tx -> Pending
        assert!(matches!(
            validate_rpc_payment(VALID_TX_HASH, ALICE_WALLET, &cfg, None, Some(&receipt)),
            Err(PaymentVerificationError::Pending(_))
        ));

        // 2. Pending tx (receipt: None) -> Pending
        assert!(matches!(
            validate_rpc_payment(VALID_TX_HASH, ALICE_WALLET, &cfg, Some(&tx), None),
            Err(PaymentVerificationError::Pending(_))
        ));

        // 3. Reverted tx (status: 0x0) -> Reverted
        let reverted = RpcTransactionReceipt {
            status: Some("0x0".to_string()),
        };
        assert!(matches!(
            validate_rpc_payment(
                VALID_TX_HASH,
                ALICE_WALLET,
                &cfg,
                Some(&tx),
                Some(&reverted)
            ),
            Err(PaymentVerificationError::Reverted(_))
        ));

        // 4. Wrong recipient -> InvalidTransaction (even if receipt is still None)
        let mut wrong_to = valid_tx();
        wrong_to.to = Some(BOB_WALLET.to_string());
        assert!(matches!(
            validate_rpc_payment(VALID_TX_HASH, ALICE_WALLET, &cfg, Some(&wrong_to), None),
            Err(PaymentVerificationError::InvalidTransaction(_))
        ));

        // 5. Wrong sender -> InvalidTransaction
        assert!(matches!(
            validate_rpc_payment(VALID_TX_HASH, BOB_WALLET, &cfg, Some(&tx), Some(&receipt)),
            Err(PaymentVerificationError::InvalidTransaction(_))
        ));

        // 6. Underpaid amount -> InvalidTransaction
        let mut underpaid = valid_tx();
        underpaid.value = "0x1".to_string();
        assert!(matches!(
            validate_rpc_payment(
                VALID_TX_HASH,
                ALICE_WALLET,
                &cfg,
                Some(&underpaid),
                Some(&receipt)
            ),
            Err(PaymentVerificationError::InvalidTransaction(_))
        ));
    }

    #[test]
    fn validates_rpc_chain_id_and_rejects_mismatch() {
        assert_eq!(validate_rpc_chain_id(Some("0x1"), 1).unwrap(), 1);
        assert_eq!(
            validate_rpc_chain_id(Some("0xaa36a7"), 11_155_111).unwrap(),
            11_155_111
        );

        let mismatch = validate_rpc_chain_id(Some("0xaa36a7"), 1)
            .expect_err("Sepolia RPC chain ID must fail when mainnet is expected");
        assert!(matches!(
            mismatch,
            PaymentVerificationError::Internal { ref message, .. }
                if message.contains("chain ID does not match")
        ));

        let missing = validate_rpc_chain_id(None, 1).expect_err("missing eth_chainId must fail");
        assert!(matches!(missing, PaymentVerificationError::Internal { .. }));
    }

    #[test]
    fn formats_payment_config_display_strings_accurately() {
        let mut cfg = sample_config();
        assert_eq!(cfg.chain_name(), "Ethereum Mainnet");
        assert_eq!(cfg.min_payment_eth_amount(), "0.001");
        assert_eq!(cfg.min_payment_eth_display(), "0.001 ETH");
        assert_eq!(cfg.access_duration_display(), "5 years");

        let proto = cfg.to_proto();
        assert_eq!(proto.chain_id, 1);
        assert_eq!(proto.chain_name, "Ethereum Mainnet");
        assert_eq!(proto.min_payment_display, "0.001 ETH");
        assert_eq!(proto.access_duration_display, "5 years");

        cfg.access_duration_secs = 365 * 86_400;
        assert_eq!(cfg.access_duration_display(), "1 year");

        cfg.access_duration_secs = 30 * 86_400;
        assert_eq!(cfg.access_duration_display(), "30 days");

        cfg.chain_id = 11_155_111;
        cfg.min_payment_wei = 1_000_000_000_000_000_000;
        cfg.access_duration_secs = 86_400;
        assert_eq!(cfg.chain_name(), "Sepolia Testnet");
        assert_eq!(cfg.min_payment_eth_amount(), "1");
        assert_eq!(cfg.min_payment_eth_display(), "1 ETH");
        assert_eq!(cfg.access_duration_display(), "1 day");

        cfg.chain_id = 8453;
        cfg.min_payment_wei = 25_000_000_000_000_000;
        cfg.access_duration_secs = 7_200;
        assert_eq!(cfg.chain_name(), "Chain 8453");
        assert_eq!(cfg.min_payment_eth_display(), "0.025 ETH");
        assert_eq!(cfg.access_duration_display(), "2 hours");
    }
}
