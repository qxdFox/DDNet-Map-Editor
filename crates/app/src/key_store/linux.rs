//! The Secret Service, which GNOME Keyring, KWallet and KeePassXC have. This follows its
//! specification: <https://specifications.freedesktop.org/secret-service-spec/latest/>

use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const SERVICE: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";

/// The session, parameters, the secret itself, and what it contains
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

struct Service {
    connection: Connection,
    attributes: HashMap<String, String>,
}

fn text(e: zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, ..) if name.ends_with("ServiceUnknown") => {
            "there is no password store, such as GNOME Keyring or KWallet".into()
        }
        e => e.to_string(),
    }
}

impl Service {
    fn new(name: &str, account: &str) -> Result<Self, String> {
        let attributes = [("application", name), ("account", account)];
        Ok(Self {
            connection: Connection::session().map_err(text)?,
            attributes: attributes.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
        })
    }

    fn proxy<'a>(&self, path: &'a str, interface: &'a str) -> Result<Proxy<'a>, String> {
        Proxy::new(&self.connection, SERVICE, path, interface).map_err(text)
    }

    fn root(&self) -> Result<Proxy<'static>, String> {
        self.proxy(ROOT, "org.freedesktop.Secret.Service")
    }

    /// Lets the service ask the user something, if it has to.
    fn ask(&self, prompt: &OwnedObjectPath) -> Result<(), String> {
        if prompt.as_str() == "/" {
            return Ok(());
        }
        let proxy = self.proxy(prompt.as_str(), "org.freedesktop.Secret.Prompt")?;
        let mut answers = proxy.receive_signal("Completed").map_err(text)?;
        proxy.call::<_, _, ()>("Prompt", &"").map_err(text)?;
        let answer = answers.next().ok_or("the password store is gone")?;
        let body = answer.body();
        let (was_dismissed, _): (bool, OwnedValue) = body.deserialize().map_err(text)?;
        match was_dismissed {
            true => Err("the password store was not unlocked".into()),
            false => Ok(()),
        }
    }

    fn unlock(&self, objects: &[OwnedObjectPath]) -> Result<(), String> {
        let root = self.root()?;
        let answer = root.call("Unlock", &(objects,)).map_err(text)?;
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = answer;
        self.ask(&prompt)
    }

    fn find(&self) -> Result<Vec<OwnedObjectPath>, String> {
        let root = self.root()?;
        let answer = root.call("SearchItems", &(&self.attributes,));
        let (mut found, locked): (Vec<_>, Vec<_>) = answer.map_err(text)?;
        if !locked.is_empty() {
            self.unlock(&locked)?;
            found.extend(locked);
        }
        Ok(found)
    }

    /// Only programs of the user can listen on this bus, so the secret is not encrypted for it.
    fn session(&self) -> Result<OwnedObjectPath, String> {
        let body = ("plain", Value::from(""));
        let answer = self.root()?.call("OpenSession", &body).map_err(text)?;
        let (_, session): (OwnedValue, OwnedObjectPath) = answer;
        Ok(session)
    }
}

pub fn load(name: &str, account: &str) -> Result<Option<String>, String> {
    let service = Service::new(name, account)?;
    let found = service.find()?;
    let Some(item) = found.first() else {
        return Ok(None);
    };
    let session = service.session()?;
    let item = service.proxy(item.as_str(), "org.freedesktop.Secret.Item")?;
    let answer = item.call("GetSecret", &(session,)).map_err(text)?;
    let (secret,): (Secret,) = answer;
    let key = String::from_utf8(secret.2).map_err(|_| "the entry is damaged".to_owned())?;
    Ok(Some(key))
}

pub fn save(name: &str, account: &str, key: &str) -> Result<(), String> {
    let service = Service::new(name, account)?;
    let path = OwnedObjectPath::try_from(COLLECTION).map_err(|e| e.to_string())?;
    service.unlock(&[path])?;
    let properties = HashMap::from([
        (
            "org.freedesktop.Secret.Item.Label",
            Value::from(format!("{name}: {account}")),
        ),
        (
            "org.freedesktop.Secret.Item.Attributes",
            Value::from(service.attributes.clone()),
        ),
    ]);
    let secret: Secret = (
        service.session()?,
        vec![],
        key.as_bytes().to_vec(),
        "text/plain".into(),
    );
    let collection = service.proxy(COLLECTION, "org.freedesktop.Secret.Collection")?;
    let answer = collection.call("CreateItem", &(properties, secret, true));
    let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = answer.map_err(text)?;
    service.ask(&prompt)
}

pub fn forget(name: &str, account: &str) -> Result<(), String> {
    let service = Service::new(name, account)?;
    for item in service.find()? {
        let item = service.proxy(item.as_str(), "org.freedesktop.Secret.Item")?;
        let prompt: OwnedObjectPath = item.call("Delete", &()).map_err(text)?;
        service.ask(&prompt)?;
    }
    Ok(())
}
