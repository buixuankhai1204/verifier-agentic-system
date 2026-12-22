use pr_reviewer_core::adapter::keychain::Keychain;
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::platform::port::secret_store::{SecretKind, SecretStore};
use secrecy::ExposeSecret;

#[tokio::test]
async fn each_kind_is_kept_apart_and_deleting_twice_is_not_an_error() {
    let keychain = Keychain::with_store(keyring_core::mock::Store::new().unwrap());
    keychain
        .save(SecretKind::AiKey(ProviderKind::Anthropic), &"first".into())
        .await
        .unwrap();
    keychain
        .save(SecretKind::AiKey(ProviderKind::Anthropic), &"second".into())
        .await
        .unwrap();

    let ai = keychain
        .read(SecretKind::AiKey(ProviderKind::Anthropic))
        .await
        .unwrap()
        .unwrap();
    let github = keychain.read(SecretKind::GithubToken).await.unwrap();
    assert_eq!(ai.expose_secret(), "second");
    assert!(github.is_none());

    keychain
        .delete(SecretKind::AiKey(ProviderKind::Anthropic))
        .await
        .unwrap();
    keychain
        .delete(SecretKind::AiKey(ProviderKind::Anthropic))
        .await
        .unwrap();
    assert!(
        keychain
            .read(SecretKind::AiKey(ProviderKind::Anthropic))
            .await
            .unwrap()
            .is_none()
    );
}
