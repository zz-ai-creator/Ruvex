//! Revocation severs the target and handler together. An in-flight operation
//! can still root their pair until the currently executing trap returns.
use super::*;
use core::num::NonZeroU16;

impl Heap {
    pub fn proxy(
        &mut self,
        target: Handle,
        handler: Handle,
        code: Option<NonZeroU16>,
    ) -> Result<Handle, StorageError> {
        if self.is_callable(target)? != code.is_some() {
            return Err(StorageError::Kind);
        }
        self.header(handler)?;
        let record = self.environment(None, 2)?;
        self.set_cell(record, 0, 0, Value::Object(target), true)?;
        self.set_cell(record, 0, 1, Value::Object(handler), true)?;
        let h = self.object()?;
        self.proxy_allocated = true;
        self.header_mut(h)?.identity = Identity::Proxy(record, code);
        Ok(h)
    }

    #[inline]
    pub fn has_proxies(&self) -> bool {
        self.proxy_allocated
    }
    #[inline]
    pub(super) fn check_proxies(&self) -> bool {
        cfg!(feature = "disable-proxy-skip") || self.proxy_allocated
    }

    #[inline]
    pub fn is_proxy(&self, h: Handle) -> Result<bool, StorageError> {
        Ok(self.check_proxies() && self.header(h)?.is_proxy())
    }

    pub fn proxy_record(&self, h: Handle) -> Result<Option<Handle>, StorageError> {
        match self.header(h)?.identity {
            Identity::Proxy(record, _) => Ok(Some(record)),
            Identity::RevokedProxy(_) => Ok(None),
            _ => Err(StorageError::Kind),
        }
    }
    pub fn proxy_parts(&self, record: Handle) -> Result<(Handle, Handle), StorageError> {
        let (Some(Value::Object(t)), Some(Value::Object(h))) =
            (self.cell(record, 0, 0)?, self.cell(record, 0, 1)?)
        else {
            return Err(StorageError::Kind);
        };
        Ok((t, h))
    }
    pub fn attach_revoker(&mut self, h: Handle, proxy: Handle) -> Result<(), StorageError> {
        self.proxy_record(proxy)?;
        let Identity::Function(CallTarget::Native(code)) = self.header(h)?.identity else {
            return Err(StorageError::Kind);
        };
        self.header_mut(h)?.identity = Identity::Revoker(proxy, code);
        Ok(())
    }
    pub fn revoke(&mut self, h: Handle) -> Result<(), StorageError> {
        let (proxy, code) = match self.header(h)?.identity {
            Identity::Revoker(p, c) => (p, c),
            Identity::SpentRevoker(_) => return Ok(()),
            _ => return Err(StorageError::Kind),
        };
        match self.header(proxy)?.identity {
            Identity::Proxy(_, call) => {
                self.header_mut(proxy)?.identity = Identity::RevokedProxy(call)
            }
            Identity::RevokedProxy(_) => {}
            _ => return Err(StorageError::Kind),
        }
        self.header_mut(h)?.identity = Identity::SpentRevoker(code);
        Ok(())
    }
}

impl Header {
    #[inline]
    pub(super) fn is_proxy(&self) -> bool {
        matches!(
            self.identity,
            Identity::Proxy(..) | Identity::RevokedProxy(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revocation_releases_only_the_edges_that_are_no_longer_live() {
        let mut heap = Heap::new(1 << 16);
        let target = heap.object().unwrap();
        let handler = heap.object().unwrap();
        let p = heap.proxy(target, handler, None).unwrap();
        let record = heap.proxy_record(p).unwrap().unwrap();
        let revoke = heap.object().unwrap();
        heap.header_mut(revoke).unwrap().identity =
            Identity::Function(CallTarget::Native(NonZeroU16::MIN));
        heap.attach_revoker(revoke, p).unwrap();
        assert_eq!(heap.collect(&[revoke]).unwrap().live_entries, 5);
        heap.revoke(revoke).unwrap();
        heap.revoke(revoke).unwrap();
        assert_eq!(heap.collect(&[revoke, p, record]).unwrap().live_entries, 5);
        assert_eq!(heap.proxy_parts(record).unwrap(), (target, handler));
        assert_eq!(heap.collect(&[revoke, p]).unwrap().live_entries, 2);
        assert_eq!(heap.proxy_record(p).unwrap(), None);
        assert!(heap.is_proxy(p).unwrap());
        assert!(heap.is_callable(revoke).unwrap());
        assert_eq!(heap.collect(&[revoke]).unwrap().live_entries, 1);
    }
}
