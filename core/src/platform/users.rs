//! Usuarios como una sección de Plataforma. Lo que hace vive en
//! `crate::users`, que también está donde no hay servidores.

use super::{Platform, PlatformSection};
use crate::users::{AdminUser, EditUserForm, NewUserForm, UserEditError, UsersState};

impl Platform {
    /// Abre Usuarios y pide la lista. Quien no es superadmin se queda donde
    /// estaba.
    pub async fn open_users(&self) {
        if self.show_section(PlatformSection::Users) {
            self.load_users().await;
        }
    }

    /// Un fallo queda en el estado.
    pub async fn load_users(&self) {
        let _ = self.core.users().load().await;
    }

    pub async fn create_user(&self, form: &NewUserForm) -> Result<AdminUser, UserEditError> {
        self.core.users().create(form).await
    }

    pub async fn update_user(&self, user_id: &str, form: &EditUserForm) -> Result<(), UserEditError> {
        self.core.users().edit(user_id, form).await
    }

    pub async fn delete_user(&self, user_id: &str) -> Result<(), UserEditError> {
        self.core.users().delete(user_id).await
    }

    pub(crate) fn users_changed(&self) {
        self.change(|_| {});
    }

    /// Lo que se pinta: nada hasta que se pidió la lista, ni a quien no es
    /// superadmin.
    pub(super) fn users_shown(&self) -> Option<UsersState> {
        Some(self.core.users().state()).filter(|users| *users != UsersState::default())
    }
}
