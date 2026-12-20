package repository

import (
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"strings"
	"time"

	"github.com/google/uuid"
	"github.com/guz-studio/cac/backend/internal/core/domain"
	"gorm.io/gorm"
	"gorm.io/gorm/clause"
)

var ErrDocOwnerNotFound = errors.New("doc owner not found")

type DocRepository struct{ db *gorm.DB }

func NewDocRepository(db *gorm.DB) *DocRepository { return &DocRepository{db: db} }

// OwnerOrg resolves the organization that owns a node, walking up the hierarchy
// (list → space, folder → space). Authorization for every doc operation hangs
// off this, so an unknown node is an error rather than a silent empty org.
func (r *DocRepository) OwnerOrg(kind domain.DocOwnerKind, id string) (string, error) {
	switch kind {
	case domain.DocOwnerSpace:
		var sp domain.TaskSpace
		if err := r.db.First(&sp, "id = ?", id).Error; err != nil {
			return "", ErrDocOwnerNotFound
		}
		return sp.OrgID, nil
	case domain.DocOwnerFolder:
		var f domain.TaskFolder
		if err := r.db.First(&f, "id = ?", id).Error; err != nil {
			return "", ErrDocOwnerNotFound
		}
		return r.OwnerOrg(domain.DocOwnerSpace, f.SpaceID)
	case domain.DocOwnerList:
		var l domain.TaskList
		if err := r.db.First(&l, "id = ?", id).Error; err != nil {
			return "", ErrDocOwnerNotFound
		}
		return r.OwnerOrg(domain.DocOwnerSpace, l.SpaceID)
	}
	return "", ErrDocOwnerNotFound
}

// Find returns the node's document, or nil when it has none yet. A node without
// a document is the normal state — the row is created on first save.
func (r *DocRepository) Find(kind domain.DocOwnerKind, id string) (*domain.Doc, error) {
	var d domain.Doc
	err := r.db.Where("owner_kind = ? AND owner_id = ?", kind, id).First(&d).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &d, nil
}

func (r *DocRepository) FindByID(id string) (*domain.Doc, error) {
	var d domain.Doc
	if err := r.db.First(&d, "id = ?", id).Error; err != nil {
		return nil, err
	}
	return &d, nil
}

// Save upserts the node's document and returns it.
func (r *DocRepository) Save(orgID string, kind domain.DocOwnerKind, id, body, userID string) (*domain.Doc, error) {
	existing, err := r.Find(kind, id)
	if err != nil {
		return nil, err
	}
	if existing == nil {
		d := &domain.Doc{
			OrgID: orgID, OwnerKind: kind, OwnerID: id, Body: body, UpdatedBy: userID,
		}
		d.ID = uuid.NewString()
		if err := r.db.Create(d).Error; err != nil {
			return nil, err
		}
		return d, nil
	}
	if err := r.db.Model(&domain.Doc{}).Where("id = ?", existing.ID).
		Updates(map[string]any{"body": body, "updated_by": userID}).Error; err != nil {
		return nil, err
	}
	return r.FindByID(existing.ID)
}

// Tabs devuelve las cuatro secciones de un documento, **siempre las cuatro**.
//
// Las que no existen vuelven vacías en vez de faltar: una pestaña sin contenido
// se pinta en gris y no se oculta, porque su ausencia dice algo del proyecto.
// Resolver eso aquí evita que cada pantalla tenga que acordarse.
func (r *DocRepository) Tabs(docID string) ([]domain.DocTab, error) {
	var guardadas []domain.DocTab
	if err := r.db.Where("doc_id = ?", docID).Find(&guardadas).Error; err != nil {
		return nil, err
	}
	out := domain.ResolveDocTabs(docID, guardadas)
	// Las secciones son un extra: si fallan, las pestañas se leen igual.
	secs, _ := r.liveSections(docID)
	for i := range out {
		if out[i].UpdatedBy != "" {
			out[i].UpdatedByName = r.AuthorName(out[i].UpdatedBy)
		}
		out[i].Sections = secs[string(out[i].Key)]
	}
	return out, nil
}

// SaveTab guarda una sección, creando el documento si aún no existía.
//
// Crear el documento aquí y no exigirlo antes: escribir en una pestaña de una
// lista que nunca tuvo documentación es la forma normal de empezar uno, y pedir
// dos llamadas para eso sólo traslada el problema a quien llame.
func (r *DocRepository) SaveTab(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, body, userID string,
) (*domain.Doc, error) {
	return r.SaveTabRenaming(orgID, kind, ownerID, key, body, userID, nil)
}

// SaveTabRenaming es `SaveTab` con los renombres que quien guarda declara
// (id de sección → título nuevo), para que la reconciliación no los adivine.
// Todo va en una transacción: el cuerpo y sus secciones no se separan.
func (r *DocRepository) saveTabRenamingRaw(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, body, userID string, renames map[string]string,
) (*domain.Doc, error) {
	var out *domain.Doc
	err := r.inTx(func(rt *DocRepository) error {
		d, changed, err := rt.saveTab(orgID, kind, ownerID, key, body, userID)
		if err != nil {
			return err
		}
		out = d
		if changed {
			rt.syncSections(tabOwner(d, key), body, renames)
		}
		return nil
	})
	return out, err
}

func (r *DocRepository) saveTab(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, body, userID string,
) (*domain.Doc, bool, error) {
	doc, err := r.Find(kind, ownerID)
	if err != nil {
		return nil, false, err
	}
	if doc == nil {
		doc = &domain.Doc{OrgID: orgID, OwnerKind: kind, OwnerID: ownerID, UpdatedBy: userID}
		doc.ID = uuid.NewString()
		if err := r.db.Create(doc).Error; err != nil {
			return nil, false, err
		}
	}

	var existente domain.DocTab
	err = r.db.Clauses(clause.Locking{Strength: "UPDATE"}).
		Where("doc_id = ? AND key = ?", doc.ID, key).First(&existente).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		t := &domain.DocTab{DocID: doc.ID, Key: key, Body: body, BodyHash: HashBody(body), UpdatedBy: userID}
		t.ID = uuid.NewString()
		if err := r.db.Create(t).Error; err != nil {
			return nil, false, err
		}
		return doc, true, nil
	}
	if err != nil {
		return nil, false, err
	}
	// Nada que guardar si nada cambió. El autoguardado dispara por tiempo, no
	// por cambio, así que sin esto cada latido escribiría una fila y correría la
	// ventana del historial sobre un texto idéntico.
	if existente.Body == body {
		return doc, false, nil
	}
	r.guardarVersion(doc.ID, key, existente.Body, userID)
	// `Updates` con mapa y no con struct: con struct, un cuerpo vaciado a
	// propósito es el valor cero y GORM no lo escribiría — vaciar una sección
	// dejaría de funcionar sin que nada se queje.
	if err := r.db.Model(&domain.DocTab{}).Where("id = ?", existente.ID).
		Updates(map[string]any{"body": body, "body_hash": HashBody(body), "updated_by": userID}).Error; err != nil {
		return nil, false, err
	}
	return doc, true, nil
}

// guardarVersion apunta el texto **anterior** antes de pisarlo.
//
// Se fusiona con la última entrada de la misma persona dentro de la ventana en
// vez de añadir otra: el autoguardado dispara cada pocos segundos, y una fila
// por pulsación deja un historial ilegible, que es un historial que no sirve
// para volver a ningún sitio. Al fusionar se conserva el cuerpo **más viejo**
// de la ventana, que es el punto al que alguien querría regresar.
//
// Un error aquí no impide guardar: perder una entrada del historial es malo,
// perder lo que la persona acaba de escribir es peor.
func (r *DocRepository) guardarVersion(docID string, key domain.DocTabKey, anterior, userID string) {
	if anterior == "" {
		return
	}
	var ultima domain.DocVersion
	err := r.db.Where("doc_id = ? AND key = ?", docID, key).
		Order("created_at DESC").First(&ultima).Error
	if err == nil && domain.DocVersionMerges(&ultima, userID, time.Now()) {
		// Ya hay una entrada de esta sesión: lo que guarda es el texto de antes
		// de empezar, así que no se toca. Sólo se corre la fecha para que la
		// ventana se mida desde la última pulsación.
		r.db.Model(&domain.DocVersion{}).Where("id = ?", ultima.ID).
			Update("created_at", time.Now())
		return
	}
	v := &domain.DocVersion{DocID: docID, Key: key, Body: anterior, AuthorID: userID}
	v.ID = uuid.NewString()
	if err := r.db.Create(v).Error; err != nil {
		return
	}
	r.podarVersiones(docID, key)
}

// podarVersiones deja las más recientes y tira el resto.
func (r *DocRepository) podarVersiones(docID string, key domain.DocTabKey) {
	var ids []string
	if err := r.db.Model(&domain.DocVersion{}).
		Where("doc_id = ? AND key = ?", docID, key).
		Order("created_at DESC").Offset(domain.DocVersionKeep).
		Pluck("id", &ids).Error; err != nil || len(ids) == 0 {
		return
	}
	r.db.Where("id IN ?", ids).Delete(&domain.DocVersion{})
}

// Versions: el historial de una sección, lo más reciente primero.
func (r *DocRepository) Versions(docID string, key domain.DocTabKey, limit int) ([]domain.DocVersion, error) {
	var out []domain.DocVersion
	if err := r.db.Where("doc_id = ? AND key = ?", docID, key).
		Order("created_at DESC").Limit(limit).Find(&out).Error; err != nil {
		return nil, err
	}
	for i := range out {
		out[i].AuthorName = r.AuthorName(out[i].AuthorID)
	}
	return out, nil
}

// FindVersion busca una entrada, comprobando que es del documento que dice.
//
// El documento se pasa aparte y se comprueba aquí: sin eso, un id de versión de
// otra organización restauraría texto ajeno sobre este documento.
func (r *DocRepository) FindVersion(docID, versionID string) (*domain.DocVersion, error) {
	var v domain.DocVersion
	if err := r.db.Where("id = ? AND doc_id = ?", versionID, docID).First(&v).Error; err != nil {
		return nil, err
	}
	return &v, nil
}

// AppendTab añade al final de una sección sin leerla antes.
//
// Y ésa es toda la razón de que exista, en vez de dejar que quien llama lea,
// concatene y guarde: mientras eso viaja, la persona que tenga ese documento
// abierto está autoguardando cada segundo y medio. Una escritura basada en una
// lectura de hace medio segundo le borra el párrafo que acaba de escribir, y no
// se entera nadie. La concatenación la hace la base, sobre la fila.
//
// No pasa por el historial a propósito: guardar sólo se apunta cuando alguien
// **edita**, y lo que llega de un mensaje no es una edición de nadie. Apuntarlo
// llenaría el historial de entradas que no corresponden a ninguna sesión de
// escritura, que es lo que hace ilegible un historial.
func (r *DocRepository) appendTabRaw(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, texto, userID string,
) (*domain.Doc, error) {
	if strings.TrimSpace(texto) == "" {
		return r.Find(kind, ownerID)
	}
	var out *domain.Doc
	err := r.inTx(func(rt *DocRepository) error {
		d, quedo, err := rt.appendTab(orgID, kind, ownerID, key, texto, userID)
		if err != nil {
			return err
		}
		out = d
		rt.syncSections(tabOwner(d, key), quedo, nil)
		return nil
	})
	return out, err
}

// appendTab devuelve también el cuerpo que quedó, que sólo se sabe después.
func (r *DocRepository) appendTab(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, texto, userID string,
) (*domain.Doc, string, error) {
	doc, err := r.Patch(orgID, kind, ownerID, nil)
	if err != nil {
		return nil, "", err
	}
	var existente domain.DocTab
	err = r.db.Where("doc_id = ? AND key = ?", doc.ID, key).First(&existente).Error
	if errors.Is(err, gorm.ErrRecordNotFound) {
		t := &domain.DocTab{DocID: doc.ID, Key: key, Body: texto, BodyHash: HashBody(texto), UpdatedBy: userID}
		t.ID = uuid.NewString()
		if err := r.db.Create(t).Error; err != nil {
			return nil, "", err
		}
		return doc, texto, nil
	}
	if err != nil {
		return nil, "", err
	}
	// La concatenación en SQL, sobre la fila: es lo que hace que no haya lectura
	// que pueda quedarse vieja. Dos líneas en blanco porque en markdown una sola
	// pega el párrafo nuevo al anterior.
	if err := r.db.Model(&domain.DocTab{}).Where("id = ?", existente.ID).
		Updates(map[string]any{
			// `COALESCE` y no `body ||` a secas: en Postgres, `NULL || 'x'` es
			// `NULL`. Una fila con el cuerpo nulo —las hay, de antes de que esta
			// tabla existiera— se vaciaría en vez de crecer, y el texto que
			// hubiera se perdería sin que nada fallara.
			"body":       gorm.Expr("COALESCE(body, '') || ?", "\n\n"+texto),
			"updated_by": userID,
		}).Error; err != nil {
		return nil, "", err
	}
	// El hash, después y sobre lo que quedó: la concatenación la hizo la base
	// —justamente para no leer antes— así que aquí todavía no se sabe el
	// resultado. Calcularlo sobre lo que se creía que había dejaría un hash que
	// no corresponde a ninguna versión, y entonces el siguiente guardado con
	// conflicto se rechazaría o se aceptaría por razones inventadas.
	var quedo string
	if err := r.db.Model(&domain.DocTab{}).Where("id = ?", existente.ID).
		Select("body").Scan(&quedo).Error; err != nil {
		return nil, "", err
	}
	if err := r.db.Model(&domain.DocTab{}).Where("id = ?", existente.ID).
		Update("body_hash", HashBody(quedo)).Error; err != nil {
		return nil, "", err
	}
	return doc, quedo, nil
}

// AppendTabSection añade `texto` al final de la sección `section` de una
// pestaña (o la crea al final si no está). Ver domain.AppendToSection.
//
// Aquí sí hay que leer, porque el sitio depende de lo que haya; para que la
// lectura no se quede vieja se hace con la fila bloqueada, en una transacción.
// Quien tenga el documento abierto y guarde después lleva un `baseHash` que ya
// no casa, y su editor lo trata como un conflicto, no como un borrado.
func (r *DocRepository) appendTabSectionRaw(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, section, texto, userID string,
) (*domain.Doc, error) {
	if strings.TrimSpace(texto) == "" {
		return r.Find(kind, ownerID)
	}
	doc, err := r.Patch(orgID, kind, ownerID, nil)
	if err != nil {
		return nil, err
	}
	err = r.db.Transaction(func(tx *gorm.DB) error {
		var t domain.DocTab
		err := tx.Clauses(clause.Locking{Strength: "UPDATE"}).
			Where("doc_id = ? AND key = ?", doc.ID, key).First(&t).Error
		if errors.Is(err, gorm.ErrRecordNotFound) {
			body := domain.AppendToSection("", section, texto)
			nt := &domain.DocTab{DocID: doc.ID, Key: key, Body: body, BodyHash: HashBody(body), UpdatedBy: userID}
			nt.ID = uuid.NewString()
			if err := tx.Create(nt).Error; err != nil {
				return err
			}
			(&DocRepository{db: tx}).syncSections(tabOwner(doc, key), body, nil)
			return nil
		}
		if err != nil {
			return err
		}
		body := domain.AppendToSection(t.Body, section, texto)
		if err := tx.Model(&domain.DocTab{}).Where("id = ?", t.ID).Updates(map[string]any{
			"body": body, "body_hash": HashBody(body), "updated_by": userID,
		}).Error; err != nil {
			return err
		}
		(&DocRepository{db: tx}).syncSections(tabOwner(doc, key), body, nil)
		return nil
	})
	if err != nil {
		return nil, err
	}
	return doc, nil
}

// HasDoc reports which of the given nodes carry a non-empty document, so the
// navigator can mark them without shipping every body.
func (r *DocRepository) HasDoc(orgID string) (map[string]domain.DocMark, error) {
	var rows []domain.Doc
	if err := r.db.Select("id", "owner_kind", "owner_id", "body", "pinned_line", "maintainer_id", "reviewed_at", "updated_at",
		"changes_requested_at", "changes_requested_by", "changes_request_note").
		Where("org_id = ?", orgID).Find(&rows).Error; err != nil {
		return nil, err
	}
	// «Tiene documentación» dejó de poder leerse de `body`.
	//
	// Desde que el texto vive en pestañas, un documento nuevo tiene el `body`
	// vacío y sólo la pestaña escrita: preguntar por `body` marcaba los viejos y
	// se saltaba todos los que se escriban a partir de ahora. Una consulta más,
	// agrupada, en vez de una por documento.
	conTexto := map[string]bool{}
	type fila struct {
		DocID string
		N     int64
	}
	var cuantas []fila
	r.db.Model(&domain.DocTab{}).
		Select("doc_id, count(*) as n").
		Where("doc_id IN (?) AND body <> ''", r.db.Model(&domain.Doc{}).Select("id").Where("org_id = ?", orgID)).
		Group("doc_id").Scan(&cuantas)
	for _, c := range cuantas {
		conTexto[c.DocID] = c.N > 0
	}

	// Los nombres de los dueños, de una vez.
	//
	// `HasDoc` corre en cada cambio de organización y detrás de cada guardado, y
	// resolver el nombre documento a documento era una consulta por fila en un
	// camino que se recorre constantemente.
	nombres := r.authorNames(rows)
	// Y cuántas páginas cuelgan de cada uno: un doc con la portada vacía y
	// páginas debajo está escrito.
	paginas := r.PageCounts(orgID)

	ahora := time.Now()
	out := make(map[string]domain.DocMark, len(rows))
	for _, d := range rows {
		tiene := domain.DocMarkWritten(conTexto[d.ID], d.Body, paginas[d.ID])
		// Un documento sin una palabra escrita pero con responsable o con línea
		// fijada sigue siendo un documento: alguien lo reclamó. Esconderlo del
		// navegador sería esconder justo el estado que hay que arreglar.
		// Y uno con cambios pedidos tampoco se esconde: es lo que hay que corregir.
		if !tiene && d.MaintainerID == "" && d.PinnedLine == "" && d.ChangesRequestedAt == nil {
			continue
		}
		out[string(d.OwnerKind)+":"+d.OwnerID] = domain.DocMark{
			Written:    tiene,
			PinnedLine: d.PinnedLine,
			Stale:      domain.DocIsStale(d.ReviewedAt, d.UpdatedAt, ahora),
			// El nombre resuelto y no sólo el id: el índice pinta «sin dueño» en
			// rojo, y para eso hace falta saber de quién es cuando sí lo tiene.
			MaintainerID:   d.MaintainerID,
			MaintainerName: nombres[d.MaintainerID],
			ReviewedAt:     d.ReviewedAt,
			Pages:          paginas[d.ID],
		}
		if d.ChangesRequestedAt != nil {
			d.ChangesRequestedByName = nombres[d.ChangesRequestedBy]
			m := out[string(d.OwnerKind)+":"+d.OwnerID]
			m.ChangesRequested = domain.ChangesRequestedOf(&d)
			out[string(d.OwnerKind)+":"+d.OwnerID] = m
		}
	}
	return out, nil
}

// authorNames resuelve de una vez los nombres de quienes mantienen estos
// documentos. Ver el comentario en `HasDoc`.
func (r *DocRepository) authorNames(docs []domain.Doc) map[string]string {
	ids := make([]string, 0, len(docs))
	visto := map[string]bool{}
	for _, d := range docs {
		for _, id := range []string{d.MaintainerID, d.ChangesRequestedBy} {
			if id != "" && !visto[id] {
				visto[id] = true
				ids = append(ids, id)
			}
		}
	}
	out := map[string]string{}
	if len(ids) == 0 {
		return out
	}
	type fila struct{ ID, Nombre string }
	var filas []fila
	r.db.Table("users").Select("id", nombreVisible+" as nombre").
		Where("id IN ?", ids).Scan(&filas)
	for _, f := range filas {
		out[f.ID] = f.Nombre
	}
	return out
}

// AuthorName resolves the "last edited by" label. Kept in the repository next to
// the other SQL rather than adding a user dependency to the doc service.
func (r *DocRepository) AuthorName(userID string) string {
	if userID == "" {
		return ""
	}
	var name string
	r.db.Table("users").Select(nombreVisible).Where("id = ?", userID).Scan(&name)
	return name
}

func (r *DocRepository) Attachments(docID string) ([]domain.DocAttachment, error) {
	var out []domain.DocAttachment
	err := r.db.Where("doc_id = ?", docID).Order("created_at ASC").Find(&out).Error
	return out, err
}

func (r *DocRepository) CreateAttachment(a *domain.DocAttachment) error {
	return r.db.Create(a).Error
}

func (r *DocRepository) FindAttachment(id string) (*domain.DocAttachment, error) {
	var a domain.DocAttachment
	if err := r.db.First(&a, "id = ?", id).Error; err != nil {
		return nil, err
	}
	return &a, nil
}

func (r *DocRepository) DeleteAttachment(id string) error {
	return r.db.Delete(&domain.DocAttachment{}, "id = ?", id).Error
}

// RestoreCitedAttachments un-deletes soft-deleted attachments cited by a
// restored document version so RawAttachment serves them again.
func (r *DocRepository) RestoreCitedAttachments(docID, body string) error {
	ids := domain.ExtractMediaCitationIDs(body)
	if len(ids) == 0 {
		return nil
	}
	return r.db.Unscoped().Model(&domain.DocAttachment{}).
		Where("doc_id = ? AND id IN ? AND deleted_at IS NOT NULL", docID, ids).
		Update("deleted_at", nil).Error
}

// Patch cambia los metadatos de un documento, creándolo si aún no había.
//
// Crear aquí por la misma razón que `SaveTab`: poner responsable a una lista que
// todavía no tiene documentación es una forma normal de empezar una —«esto es
// mío, ya lo escribiré»— y exigir que exista primero sólo traslada el problema
// a quien llame.
func (r *DocRepository) Patch(
	orgID string, kind domain.DocOwnerKind, ownerID string, fields map[string]any,
) (*domain.Doc, error) {
	doc, err := r.Find(kind, ownerID)
	if err != nil {
		return nil, err
	}
	if doc == nil {
		doc = &domain.Doc{OrgID: orgID, OwnerKind: kind, OwnerID: ownerID}
		doc.ID = uuid.NewString()
		if err := r.db.Create(doc).Error; err != nil {
			return nil, err
		}
	}
	if len(fields) > 0 {
		// Mapa y no struct: quitar el responsable o vaciar la línea fijada son
		// valores cero, y con struct GORM los ignoraría — borrar dejaría de
		// funcionar sin que nada se queje.
		if err := r.db.Model(&domain.Doc{}).Where("id = ?", doc.ID).
			Updates(fields).Error; err != nil {
			return nil, err
		}
	}
	return r.FindByID(doc.ID)
}

// Miembro es un nombre y su id, para resolver «lo decidió Jose».
type Miembro struct {
	ID     string
	Nombre string
}

// MembersMatching busca a una persona de la organización por cómo se la llama.
//
// Coincidencia exacta y sin distinguir mayúsculas, contra el nombre **o** el
// usuario: quien escribe «Jose Guzman» y quien escribe «jguzman» se refieren a la
// misma persona, y hacer que un agente adivine cuál de los dos campos mirar es
// pedirle que conozca el esquema.
//
// Devuelve todas las coincidencias a propósito. Con dos personas que se llaman
// igual, elegir una por orden de tabla firma una decisión con el nombre
// equivocado en un registro que no se puede borrar; quien llama tiene que
// enterarse y desempatar.
func (r *DocRepository) MembersMatching(orgID, query string) []Miembro {
	var out []Miembro
	q := strings.TrimSpace(query)
	if orgID == "" || q == "" {
		return out
	}
	r.db.Table("users").
		Select("users.id as id, "+nombreVisible+" as nombre").
		Joins("JOIN org_memberships m ON m.user_id = users.id AND m.org_id = ?", orgID).
		Where("LOWER(users.name) = LOWER(?) OR LOWER(users.username) = LOWER(?)", q, q).
		Scan(&out)
	return out
}

// OrgMemberNames lista a quién se puede nombrar, para que un fallo sirva.
//
// Un «no encontré a esa persona» a secas deja a un agente adivinando. Con la
// lista delante, corrige en el siguiente intento en vez de probar variantes.
func (r *DocRepository) OrgMemberNames(orgID string) []string {
	var out []string
	if orgID == "" {
		return out
	}
	r.db.Table("users").
		Select(nombreVisible).
		Joins("JOIN org_memberships m ON m.user_id = users.id AND m.org_id = ?", orgID).
		Order("2").Limit(60).Scan(&out)
	return out
}

// SuperadminIDs son quienes hoy pueden firmar una revisión.
//
// Hace falta para pedir una (#92): avisar sólo al responsable del doc sería
// pedirle algo que, si no es superadmin, no puede cumplir.
func (r *DocRepository) SuperadminIDs() ([]string, error) {
	var ids []string
	err := r.db.Model(&domain.User{}).Where("is_superadmin = ?", true).Pluck("id", &ids).Error
	return ids, err
}

// OwnerName es cómo se llama aquello de lo que es el documento: el espacio, la
// carpeta o la lista. Es lo que dice un aviso para que se sepa de qué doc habla
// sin abrirlo.
func (r *DocRepository) OwnerName(kind domain.DocOwnerKind, id string) string {
	table := map[domain.DocOwnerKind]string{
		domain.DocOwnerSpace:  "task_spaces",
		domain.DocOwnerFolder: "task_folders",
		domain.DocOwnerList:   "task_lists",
	}[kind]
	if table == "" || id == "" {
		return ""
	}
	var name string
	r.db.Table(table).Select("name").Where("id = ?", id).Scan(&name)
	return name
}

// TaskOrgID dice de qué organización es una tarea viva, y "" si no hay ninguna
// con ese id —o si está borrada—.
//
// Lo usa la decisión que dice venir de una tarea: el registro no se puede
// borrar, así que ese enlace tiene que apuntar a algo que exista y sea de la
// misma organización (#91). El error se devuelve, no se traga: una consulta
// rota que contestara «ninguna» rechazaría decisiones buenas sin decir por qué,
// que es exactamente como falló la guarda de la bandeja (#70).
func (r *DocRepository) TaskOrgID(taskID string) (string, error) {
	var org string
	err := r.db.Raw(`SELECT COALESCE(org_id, '') FROM items WHERE id = ? AND deleted_at IS NULL`, taskID).
		Scan(&org).Error
	return org, err
}

// IsMember dice si alguien pertenece a una organización.
//
// Aquí y no llamando al repositorio de organizaciones para no atar los dos: lo
// único que hace falta es esta pregunta, y es una fila.
func (r *DocRepository) IsMember(orgID, userID string) bool {
	var n int64
	if err := r.db.Model(&domain.OrgMembership{}).
		Where("org_id = ? AND user_id = ?", orgID, userID).Count(&n).Error; err != nil {
		return false
	}
	return n > 0
}

// AddDecision apunta una decisión. No hay editar ni borrar: ver `Decision`.
//
// Si ya hay una escrita con ese mismo comentario, se devuelve la que había en
// vez de escribir otra. El registro no se puede podar, así que un reintento que
// dejara dos entradas idénticas las dejaría para siempre.
func (r *DocRepository) addDecisionRaw(d *domain.Decision) (*domain.Decision, error) {
	if d.OriginCommentID != "" {
		var ya domain.Decision
		if err := r.db.Where("origin_comment_id = ?", d.OriginCommentID).First(&ya).Error; err == nil {
			return &ya, nil
		}
	}
	d.ID = uuid.NewString()
	if d.DecidedAt.IsZero() {
		d.DecidedAt = time.Now()
	}
	if err := r.db.Create(d).Error; err != nil {
		return nil, err
	}
	return d, nil
}

// Decisions: el registro de un documento, lo más reciente primero.
//
// El título de la tarea de origen se resuelve aquí: sin él, el enlace de vuelta
// sería un identificador, y nadie reconoce una tarea por su uuid.
func (r *DocRepository) Decisions(docID string) ([]domain.Decision, error) {
	var out []domain.Decision
	if err := r.db.Where("doc_id = ?", docID).
		Order("decided_at DESC").Find(&out).Error; err != nil {
		return nil, err
	}
	by := r.supersededBy(docID)
	ids := make([]string, len(out))
	for i := range out {
		ids[i] = out[i].ID
	}
	// Los enlaces son un extra: si fallan, el registro se lee igual.
	links, _ := r.decisionLinks(ids)
	for i := range out {
		r.resolveDecision(&out[i])
		out[i].SupersededByID = by[out[i].ID]
		out[i].Links = orEmpty(links[out[i].ID])
	}
	return out, nil
}

func orEmpty(l []domain.DecisionLinkView) []domain.DecisionLinkView {
	if l == nil {
		return []domain.DecisionLinkView{}
	}
	return l
}

// DocOrgID: la org de un documento, o "" si no existe.
func (r *DocRepository) DocOrgID(docID string) string {
	var org string
	r.db.Model(&domain.Doc{}).Select("org_id").Where("id = ?", docID).Scan(&org)
	return org
}

// DecisionByID: una entrada suelta, resuelta como las del registro.
func (r *DocRepository) DecisionByID(id string) (*domain.Decision, error) {
	var d domain.Decision
	if err := r.db.Where("id = ?", id).First(&d).Error; err != nil {
		return nil, err
	}
	r.resolveDecision(&d)
	d.SupersededByID = r.supersededBy(d.DocID)[d.ID]
	links, _ := r.decisionLinks([]string{d.ID})
	d.Links = orEmpty(links[d.ID])
	return &d, nil
}

// DecisionBySourceURL: la decisión de esa organización que ya se apuntó desde
// esa fuente de fuera, o nil. Ver `Decision.SourceURL`.
func (r *DocRepository) DecisionBySourceURL(orgID, url string) *domain.Decision {
	if orgID == "" || url == "" {
		return nil
	}
	var id string
	r.db.Raw(`SELECT x.id FROM decisions x JOIN docs d ON d.id = x.doc_id
		WHERE d.org_id = ? AND x.source_url = ? ORDER BY x.decided_at DESC, x.id DESC LIMIT 1`, orgID, url).Scan(&id)
	if id == "" {
		return nil
	}
	d, err := r.DecisionByID(id)
	if err != nil {
		return nil
	}
	return d
}

// resolveDecision pone los nombres que se pintan: quién la tomó y de dónde
// salió.
func (r *DocRepository) resolveDecision(d *domain.Decision) {
	d.AuthorName = r.AuthorName(d.AuthorID)
	switch d.Origin {
	case domain.DecisionFromTask:
		r.db.Model(&domain.Task{}).Select("title").
			Where("id = ?", d.OriginTaskID).Scan(&d.OriginTitle)
	case domain.DecisionFromMessage:
		// Un canal **es** un espacio: el chat cuelga del espacio y no tiene
		// tabla propia (ver `ChatMessage.SpaceID`). El nombre que se pinta en
		// «en #Portento» es el del espacio.
		r.db.Model(&domain.TaskSpace{}).Select("name").
			Where("id = ?", d.OriginChannelID).Scan(&d.OriginTitle)
	}
}

// supersededBy: de cada decisión de un documento que fue sustituida, cuál la
// sustituyó. Una consulta para todo el registro, no una por entrada.
//
// La que sustituye puede vivir en otro documento de la org (se lleva una
// decisión al nodo donde se busca), así que se mira por la vieja, no por el
// documento de la nueva.
func (r *DocRepository) supersededBy(docID string) map[string]string {
	type row struct{ ID, SupersedesID string }
	var rows []row
	r.db.Table("decisions AS n").Select("n.id, n.supersedes_id").
		Joins("JOIN decisions o ON o.id = n.supersedes_id").
		Where("o.doc_id = ?", docID).Scan(&rows)
	out := map[string]string{}
	for _, x := range rows {
		out[x.SupersedesID] = x.ID
	}
	return out
}

// DocForList resuelve el documento de la lista a la que pertenece una tarea.
//
// Es lo que hace que una decisión tomada en una tarjeta aterrice en la
// documentación del proyecto sin que nadie tenga que copiarla: se decide donde
// se estaba trabajando y se guarda donde se va a buscar.
func (r *DocRepository) DocForList(listID string) (*domain.Doc, error) {
	return r.Find(domain.DocOwnerList, listID)
}

// HashBody identifica una versión de un texto.
//
// El mismo sha256 que usan las notas (`service.hashBody`), duplicado aquí en vez
// de compartido porque el repositorio no importa el servicio y darle la vuelta a
// esa dependencia por una línea sería peor que la línea.
func HashBody(body string) string {
	sum := sha256.Sum256([]byte(body))
	return hex.EncodeToString(sum[:])
}
