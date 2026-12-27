package domain

import "time"

// ClientGrant deja ver a una cuenta un espacio como cliente. No es una
// membresía: quien sólo tiene concesiones no pertenece a la organización, así
// que ninguna ruta que autorice por membresía le contesta.
type ClientGrant struct {
	UserID  string `gorm:"type:varchar(36);primaryKey"       json:"userId"`
	SpaceID string `gorm:"type:varchar(36);primaryKey"       json:"spaceId"`
	OrgID   string `gorm:"type:varchar(36);index;not null"   json:"orgId"`
	// CreatedAccount: la cuenta nació como cuenta de cliente. Sigue restringida
	// aunque se le quiten todos los espacios.
	CreatedAccount  bool   `gorm:"not null;default:false"    json:"-"`
	CreatedByUserID string `gorm:"type:varchar(36);not null" json:"-"`
	// PendingEmail: el correo que falta confirmar para que la concesión valga.
	// Vacío es que ya vale.
	PendingEmail string     `gorm:"type:varchar(255);not null;default:''" json:"-"`
	CreatedAt    time.Time  `json:"createdAt"`
	RevokedAt    *time.Time `json:"-"`
}

type InviteClientRequest struct {
	Name     string   `json:"name"     validate:"notblank,max=120"`
	Email    string   `json:"email"    validate:"required,email,max=255"`
	SpaceIDs []string `json:"spaceIds" validate:"required,min=1,max=50,dive,required,max=36"`
}

type SetClientSpacesRequest struct {
	SpaceIDs []string `json:"spaceIds" validate:"required,min=1,max=50,dive,required,max=36"`
}

// ClientAssigned: la cuenta ya existía y se le asignaron los espacios.
const (
	ClientAssigned = "assigned"
	// ClientAwaiting: asignados, a la espera de que confirme su correo.
	ClientAwaiting = "awaiting-confirmation"
)

// OrgClient es una cuenta de cliente vista por el admin de la organización.
type OrgClient struct {
	UserID   string   `json:"userId"`
	Name     string   `json:"name"`
	Email    string   `json:"email"`
	Pending  bool     `json:"pending"`
	SpaceIDs []string `json:"spaceIds" gorm:"-"`
	// AwaitingConfirmation: falta que confirme su correo para ver algo.
	AwaitingConfirmation bool `json:"awaitingConfirmation"`
}

// Lo que sigue es todo lo que una cuenta de cliente lee. Son tipos propios, y
// no los de la consola, para que un campo nuevo allá no aparezca aquí solo.

type ClientSpace struct {
	ID      string `json:"id"`
	Name    string `json:"name"`
	Color   string `json:"color"`
	OrgName string `json:"orgName"`
}

type ClientItem struct {
	ID        string       `json:"id"`
	Folio     string       `json:"folio" gorm:"-"`
	Title     string       `json:"title"`
	Status    ReportStatus `json:"status"`
	CreatedAt time.Time    `json:"createdAt"`
	UpdatedAt time.Time    `json:"updatedAt"`
	Slug      string       `json:"-"`
	Seq       int          `json:"-"`
}

type ClientItemList struct {
	Items  []ClientItem `json:"items"`
	Total  int64        `json:"total"`
	Limit  int          `json:"limit"`
	Offset int          `json:"offset"`
}

type ClientImage struct {
	ID          string `json:"id"`
	FileName    string `json:"fileName"`
	ContentType string `json:"contentType"`
}

type ClientComment struct {
	ID string `json:"id"`
	// Author: "team" o "client".
	Author     string        `json:"author"`
	AuthorName string        `json:"authorName,omitempty"`
	Mine       bool          `json:"mine"`
	Body       string        `json:"body"`
	CreatedAt  time.Time     `json:"createdAt"`
	Images     []ClientImage `json:"images"`
}

type ClientItemDetail struct {
	ClientItem
	Description string          `json:"description"`
	Images      []ClientImage   `json:"images"`
	Comments    []ClientComment `json:"comments"`
}
