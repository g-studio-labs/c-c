package service

import (
	"errors"
	"strings"
	"time"

	"github.com/guz-studio/cac/backend/internal/core/domain"
	lg "github.com/guz-studio/cac/backend/internal/core/logger"
	"github.com/guz-studio/cac/backend/internal/core/repository"
)

var (
	// ErrNotAColleague: el responsable propuesto no está en la organización.
	ErrNotAColleague = errors.New("that person is not in this organization")
	// ErrDocConflict: alguien guardó esa sección entre la lectura y el guardado.
	ErrDocConflict = errors.New("this section changed since you read it")
	// ErrChangesNeedANote: pedir cambios sin decir cuáles.
	ErrChangesNeedANote = errors.New("say what to change")
)

type DocService struct {
	repo *repository.DocRepository
	// inbox avisa de las revisiones pedidas. Opcional: sin él, pedir una
	// revisión la deja apuntada en el doc igual, sólo que sin aviso.
	inbox Notifier
	// pins avisa al panel «En vivo» cuando cambia una página fijada.
	pins *PinService
}

func NewDocService(repo *repository.DocRepository) *DocService {
	return &DocService{repo: repo}
}

// WithNotifier le da al servicio por dónde avisar. Aparte del constructor para
// no obligar a cada prueba a montar la campana.
func (s *DocService) WithNotifier(n Notifier) *DocService {
	s.inbox = n
	return s
}

// WithPins: por dónde avisar de que cambió una página fijada.
func (s *DocService) WithPins(p *PinService) *DocService {
	s.pins = p
	return s
}

func (s *DocService) pageChanged(p *domain.DocPage) {
	if s.pins != nil && p != nil {
		s.pins.PageChanged(p.OrgID, p.ID)
	}
}

func (s *DocService) OwnerOrg(kind domain.DocOwnerKind, id string) (string, error) {
	return s.repo.OwnerOrg(kind, id)
}

// Get returns the node's document. Never an error for "not written yet": an
// empty overview is the normal starting state, and the caller renders the same
// editor either way.
func (s *DocService) Get(kind domain.DocOwnerKind, id string) (*domain.Doc, error) {
	d, err := s.repo.Find(kind, id)
	if err != nil || d == nil {
		return nil, err
	}
	s.stampAuthor(d)
	return d, nil
}

func (s *DocService) Save(orgID string, kind domain.DocOwnerKind, id, body, userID string) (*domain.Doc, error) {
	before := ""
	if prev, err := s.repo.Find(kind, id); err == nil && prev != nil {
		before = prev.Body
	}
	d, err := s.repo.Save(orgID, kind, id, body, userID)
	if err != nil {
		return nil, err
	}
	if err := s.repo.RestoreCitedAttachments(d.ID, body); err != nil {
		return nil, err
	}
	s.dropRemovedAttachments(d.ID, before, body)
	s.stampAuthor(d)
	return d, nil
}

// Tabs: las cuatro secciones, con las vacías incluidas.
func (s *DocService) Tabs(docID string) ([]domain.DocTab, error) { return s.repo.Tabs(docID) }

// SaveTab guarda una sección y limpia los adjuntos que dejaron de citarse.
//
// La limpieza mira **el documento entero**, no sólo la pestaña que se guarda: un
// fichero citado desde Overview y desde Runbook no puede borrarse porque una de
// las dos lo suelte.
func (s *DocService) SaveTab(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, body, userID string, baseHash *string,
) (*domain.Doc, error) {
	return s.SaveTabRenaming(orgID, kind, ownerID, key, body, userID, baseHash, nil)
}

// SaveTabRenaming es `SaveTab` con los renombres de sección que declara quien
// guarda (ver `SaveDocRequest.SectionRenames`).
func (s *DocService) SaveTabRenaming(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, body, userID string, baseHash *string, renames map[string]string,
) (*domain.Doc, error) {
	if domain.DocBodyTooLong(body) {
		return nil, ErrDocBodyTooLong
	}
	antes, hashActual := "", ""
	if doc, err := s.repo.Find(kind, ownerID); err == nil && doc != nil {
		if tabs, err := s.repo.Tabs(doc.ID); err == nil {
			for _, t := range tabs {
				if t.Key == key {
					antes, hashActual = t.Body, t.BodyHash
				}
			}
		}
	}
	// Alguien guardó entre la lectura y esto. Se rechaza en vez de aplicar:
	// aplicarlo borraría su párrafo sin que nadie se entere, que con un agente
	// escribiendo por MCP deja de ser un caso raro. Ver `DocSaveConflicts`.
	//
	// Rechazar y no archivar la versión perdedora aparte —como hacen las notas,
	// que crean una página hija— porque una pestaña no tiene dónde ponerla, y
	// porque quien llama sigue teniendo su texto: devolverle el actual le deja
	// fundir en un solo viaje.
	if domain.DocSaveConflicts(hashActual, baseHash) {
		return nil, ErrDocConflict
	}
	doc, err := s.repo.SaveTabRenaming(orgID, kind, ownerID, key, body, userID, renames)
	if err != nil {
		return nil, err
	}
	if err := s.repo.RestoreCitedAttachments(doc.ID, body); err != nil {
		return nil, err
	}
	if antes != body {
		// Ya guardado: `AttachmentCited` pregunta a la base por todas las
		// pestañas y páginas, la que se acaba de escribir incluida.
		s.pruneUncited(doc.ID, antes, body)
	}
	s.stampAuthor(doc)
	return doc, nil
}

// AppendTab añade al final de una pestaña, o de una sección suya si se nombra
// (`section`: una trampa va a «Trampas que ya han mordido», no al final). Ver
// el repositorio para por qué no es leer, concatenar y guardar.
func (s *DocService) AppendTab(
	orgID string, kind domain.DocOwnerKind, ownerID string,
	key domain.DocTabKey, section, texto, userID string,
) (*domain.Doc, error) {
	var doc *domain.Doc
	var err error
	if strings.TrimSpace(section) != "" {
		doc, err = s.repo.AppendTabSection(orgID, kind, ownerID, key, section, texto, userID)
	} else {
		doc, err = s.repo.AppendTab(orgID, kind, ownerID, key, texto, userID)
	}
	if err != nil {
		return nil, err
	}
	if err := s.repo.RestoreCitedAttachments(doc.ID, texto); err != nil {
		return nil, err
	}
	s.stampAuthor(doc)
	return doc, nil
}

// Versions: el historial de una sección.
func (s *DocService) Versions(docID string, key domain.DocTabKey) ([]domain.DocVersion, error) {
	return s.repo.Versions(docID, key, domain.DocVersionKeep)
}

// Restore devuelve una sección a un estado anterior.
//
// Restaurar **es** un guardado, no una operación aparte: pasa por `SaveTab`, así
// que el texto que se está pisando entra al historial como cualquier otro. Sin
// eso, deshacer sería la única acción de la que no se puede volver.
func (s *DocService) Restore(
	orgID string, kind domain.DocOwnerKind, ownerID string, docID, versionID, userID string,
) (*domain.Doc, error) {
	v, err := s.repo.FindVersion(docID, versionID)
	if err != nil {
		return nil, err
	}
	if err := s.repo.RestoreCitedAttachments(docID, v.Body); err != nil {
		return nil, err
	}
	var baseHash *string
	if tabs, err := s.repo.Tabs(docID); err == nil {
		for _, t := range tabs {
			if t.Key == v.Key {
				h := t.BodyHash
				baseHash = &h
				break
			}
		}
	}
	return s.SaveTab(orgID, kind, ownerID, v.Key, v.Body, userID, baseHash)
}

// ErrDecisionUnaddressed: el origen no trae con qué volver.
var ErrDecisionUnaddressed = errors.New("a decision needs somewhere to come back to")

// ErrDecisionOriginNotHere: la tarea de la que dice venir no existe, o es de
// otra organización.
var ErrDecisionOriginNotHere = errors.New("that task is not in this organization")

// ErrDecisionSupersedesNotHere: la decisión que dice sustituir no existe o es
// de otra organización. ErrDecisionAlreadySuperseded: ya la sustituyó otra; la
// nueva tiene que nombrar a ésa, que es la vigente.
var (
	ErrDecisionSupersedesNotHere = errors.New("that decision is not in this organization")
	ErrDecisionAlreadySuperseded = errors.New("that decision was already superseded")
)

// Decision: una entrada del registro, con su cuerpo y a quién sustituye o quién
// la sustituyó. Hasta el 22-oct-2026 no había forma de leer una suelta.
func (s *DocService) Decision(id string) (*domain.Decision, error) {
	return s.repo.DecisionByID(id)
}

// Decisions: el registro de un documento.
func (s *DocService) Decisions(docID string) ([]domain.Decision, error) {
	return s.repo.Decisions(docID)
}

// AddDecision apunta una decisión en el documento de un nodo.
//
// Crea el documento si no había, igual que `SaveTab`: decidir algo sobre un
// proyecto que nadie documentó todavía es la forma más natural de que empiece a
// haber documentación, y pedir que exista antes sólo mueve el problema.
func (s *DocService) AddDecision(
	orgID string, kind domain.DocOwnerKind, ownerID, userID, commentID, via string, req domain.DecisionRequest,
) (*domain.Decision, error) {
	if !domain.DecisionIsAddressed(req) {
		return nil, ErrDecisionUnaddressed
	}
	// Y si dice venir de una tarea, que la tarea exista y sea de aquí.
	//
	// El registro no se puede borrar, así que un enlace de vuelta a una tarea
	// que no existe —o a la de otro cliente— se quedaría ahí para siempre. Antes
	// sólo se comprobaba que el id no viniera vacío, y por eso el MCP fijaba el
	// origen en «doc» y no dejaba nombrar la tarea (#91). Con esto el enlace ya
	// no puede mentir, y el MCP puede pasarlo.
	if domain.DecisionOrigin(req.Origin) == domain.DecisionFromTask {
		org, err := s.repo.TaskOrgID(req.OriginTaskID)
		if err != nil {
			return nil, err
		}
		if org == "" || org != orgID {
			return nil, ErrDecisionOriginNotHere
		}
	}
	// Si viene de fuera y ya está apuntada, es ésa: no se escribe otra.
	// Sin fuente no hay nada que comparar (`DecisionBySourceURL` da nil).
	// Salvo que venga a sustituirla: el comentario de fuera se corrigió después
	// de copiarlo (pasó el 12-nov en PROTEUS-314), y la corrección entra como
	// la que reemplaza a la que había, con la misma fuente.
	source := strings.TrimSpace(req.SourceURL)
	if ya := s.repo.DecisionBySourceURL(orgID, source); ya != nil && strings.TrimSpace(req.Supersedes) != ya.ID {
		ya.AlreadyRecorded = true
		return ya, nil
	}
	// Quién la tomó, si no es quien la escribe. Ver `DecisionRequest.DecidedBy`.
	autor := userID
	if strings.TrimSpace(req.DecidedBy) != "" {
		quienes := s.repo.MembersMatching(orgID, req.DecidedBy)
		if len(quienes) != 1 {
			return nil, &ErrNoSuchColleague{
				Buscado: req.DecidedBy,
				// Con varias coincidencias se ofrecen ésas; sin ninguna, todas.
				// En los dos casos lo que hace falta es una lista de la que elegir.
				Opciones: aQuienesSePuedeNombrar(quienes, s.repo.OrgMemberNames(orgID)),
			}
		}
		autor = quienes[0].ID
	}
	// `Patch` sin campos crea el documento y devuelve el que ya hubiera.
	doc, err := s.repo.Patch(orgID, kind, ownerID, nil)
	if err != nil {
		return nil, err
	}
	// A quién sustituye, si lo dice: una de esta org y que siga vigente. El
	// registro no se borra, así que un «sustituye a» que apunte a otra org o a
	// una ya sustituida se quedaría mintiendo para siempre.
	//
	// Puede ser de **otro documento**: así se lleva una decisión al nodo donde
	// se va a buscar. Hasta el 29-oct-2026 tenía que ser del mismo, y las
	// decisiones de un tema repartidas entre una lista y su espacio no había
	// forma de juntarlas (command-and-control-250).
	supersedes := strings.TrimSpace(req.Supersedes)
	if supersedes != "" {
		old, err := s.repo.DecisionByID(supersedes)
		if err != nil || old == nil || s.repo.DocOrgID(old.DocID) != orgID {
			return nil, ErrDecisionSupersedesNotHere
		}
		if old.SupersededByID != "" {
			return nil, ErrDecisionAlreadySuperseded
		}
	}
	// A qué se aplica: el origen y lo que se nombre, todo de esta org y vivo.
	taskIDs := append([]string{}, req.TaskIDs...)
	if domain.DecisionOrigin(req.Origin) == domain.DecisionFromTask {
		taskIDs = append([]string{req.OriginTaskID}, taskIDs...)
	}
	if err := s.linksAreHere(orgID, req.TaskIDs, req.SectionIDs); err != nil {
		return nil, err
	}
	d := &domain.Decision{
		SupersedesID: supersedes,
		DocID:        doc.ID, Title: strings.TrimSpace(req.Title), Body: req.Body,
		Tag: strings.TrimSpace(req.Tag), AuthorID: autor, Via: via,
		Origin:          domain.DecisionOrigin(req.Origin),
		OriginTaskID:    req.OriginTaskID,
		OriginMessageID: req.OriginMessageID,
		OriginChannelID: req.OriginChannelID,
		OriginCommentID: commentID,
		SourceURL:       source,
		SourceAuthor:    strings.TrimSpace(req.SourceAuthor),
	}
	return s.repo.AddDecisionWithLinks(d, orgID, taskIDs, req.SectionIDs)
}

// ErrDecisionLinkNotHere: una tarea o una sección que se quiere enlazar no
// existe, ya no está, o es de otra organización. El enlace se quedaría
// mintiendo en un registro que no se borra.
var ErrDecisionLinkNotHere = errors.New("that task or section is not in this organization")

// linksAreHere comprueba que cada tarea y cada sección es de la org y sigue
// viva. Los errores de la base se devuelven, no se toman por «no está».
func (s *DocService) linksAreHere(orgID string, taskIDs, sectionIDs []string) error {
	for _, id := range taskIDs {
		org, err := s.repo.TaskOrgID(id)
		if err != nil {
			return err
		}
		if org == "" || org != orgID {
			return ErrDecisionLinkNotHere
		}
	}
	for _, id := range sectionIDs {
		org, err := s.repo.SectionOrgID(id)
		if err != nil {
			return err
		}
		if org == "" || org != orgID {
			return ErrDecisionLinkNotHere
		}
	}
	return nil
}

// LinkDecision enlaza una decisión que ya existe a más tareas o secciones de
// su org. `orgID` es la de la decisión, que comprueba quien llama.
func (s *DocService) LinkDecision(decisionID, orgID, userID, via string, req domain.DecisionLinksRequest) error {
	if len(req.TaskIDs) == 0 && len(req.SectionIDs) == 0 {
		return nil
	}
	if err := s.linksAreHere(orgID, req.TaskIDs, req.SectionIDs); err != nil {
		return err
	}
	return s.repo.LinkDecision(decisionID, orgID, req.TaskIDs, req.SectionIDs, userID, via)
}

// SearchSections: secciones de la org por su título, para enlazarlas.
func (s *DocService) SearchSections(orgID, q string) ([]domain.DocSectionHit, error) {
	return s.repo.SearchSections(orgID, strings.TrimSpace(q), 20)
}

// UnlinkDecision quita un enlace, marcándolo. Ver `DecisionLink`.
func (s *DocService) UnlinkDecision(decisionID, linkID, userID string) error {
	return s.repo.UnlinkDecision(decisionID, linkID, userID)
}

// DecisionFromTask apunta una decisión tomada dentro de una tarjeta.
//
// El documento sale de la **lista** a la que pertenece la tarea: se decide donde
// se estaba trabajando y se guarda donde alguien va a ir a buscarlo. Sin esto,
// una decisión tomada en un hilo se queda en ese hilo, que es exactamente lo que
// pasa hoy y por lo que la misma discusión se repite cada pocos meses.
func (s *DocService) DecisionFromTask(
	orgID, listID, taskID, userID, commentID, via string, req domain.DecisionRequest,
) (*domain.Decision, error) {
	req.Origin = string(domain.DecisionFromTask)
	req.OriginTaskID = taskID
	return s.AddDecision(orgID, domain.DocOwnerList, listID, userID, commentID, via, req)
}

// ErrNoSuchColleague: el nombre no identifica a una persona, y dice a quiénes sí.
type ErrNoSuchColleague struct {
	Buscado  string
	Opciones []string
}

func (e *ErrNoSuchColleague) Error() string {
	if len(e.Opciones) == 0 {
		return "no member of this organization is called " + e.Buscado
	}
	return "\"" + e.Buscado + "\" does not name exactly one member of this organization. Try: " +
		strings.Join(e.Opciones, ", ")
}

// aQuienesSePuedeNombrar: las coincidencias si las hubo, y si no, todo el equipo.
func aQuienesSePuedeNombrar(quienes []repository.Miembro, todos []string) []string {
	if len(quienes) == 0 {
		return todos
	}
	out := make([]string, 0, len(quienes))
	for _, m := range quienes {
		out = append(out, m.Nombre)
	}
	return out
}

func (s *DocService) HasDoc(orgID string) (map[string]domain.DocMark, error) {
	return s.repo.HasDoc(orgID)
}

func (s *DocService) FindByID(id string) (*domain.Doc, error) { return s.repo.FindByID(id) }

func (s *DocService) Attachments(docID string) ([]domain.DocAttachment, error) {
	atts, err := s.repo.Attachments(docID)
	if err != nil {
		return nil, err
	}
	for i := range atts {
		atts[i].NormalizeURL()
	}
	return atts, nil
}

func (s *DocService) AddAttachment(a *domain.DocAttachment) error {
	return s.repo.CreateAttachment(a)
}

func (s *DocService) FindAttachment(id string) (*domain.DocAttachment, error) {
	return s.repo.FindAttachment(id)
}

func (s *DocService) DeleteAttachment(id string) error { return s.repo.DeleteAttachment(id) }

// dropRemovedAttachments mirrors the task rule: a file stops being listed when
// the reference the user just deleted was in the previous text and is gone from
// the new one. Narrow on purpose — pruning everything unreferenced would delete
// an image pasted seconds ago that hasn't been saved into any text yet.
func (s *DocService) dropRemovedAttachments(docID, before, after string) {
	if before == "" || before == after {
		return
	}
	atts, err := s.repo.Attachments(docID)
	if err != nil {
		return
	}
	for _, a := range atts {
		if !strings.Contains(before, a.ID) || strings.Contains(after, a.ID) {
			continue
		}
		if err := s.repo.DeleteAttachment(a.ID); err != nil {
			lg.Error("drop removed doc attachment " + a.ID + ": " + err.Error())
		}
	}
}

// stampAuthor fills the display names the row only stores as ids, and resuelve
// la frescura, que depende de qué día es hoy y por eso no está guardada.
func (s *DocService) stampAuthor(d *domain.Doc) {
	if d == nil {
		return
	}
	d.UpdatedByName = s.repo.AuthorName(d.UpdatedBy)
	if d.MaintainerID != "" {
		d.MaintainerName = s.repo.AuthorName(d.MaintainerID)
	}
	if d.ReviewedBy != "" {
		d.ReviewedByName = s.repo.AuthorName(d.ReviewedBy)
	}
	if d.ReviewRequestedBy != "" {
		d.ReviewRequestedByName = s.repo.AuthorName(d.ReviewRequestedBy)
	}
	if d.ChangesRequestedBy != "" {
		d.ChangesRequestedByName = s.repo.AuthorName(d.ChangesRequestedBy)
	}
	d.Stale = domain.DocIsStale(d.ReviewedAt, d.UpdatedAt, time.Now())
}

// Patch cambia responsable, revisión y línea fijada.
//
// El responsable se comprueba contra la organización: apuntar a alguien de fuera
// deja un documento cuyo dueño nadie puede ver y que por tanto nadie va a
// revisar nunca. Vaciarlo sí se permite —«esto no tiene dueño» es un estado
// real, y el índice lo pinta en rojo justamente para que se note.
func (s *DocService) Patch(
	orgID string, kind domain.DocOwnerKind, ownerID, userID string, req domain.PatchDocRequest,
) (*domain.Doc, error) {
	fields := map[string]any{}
	if req.MaintainerID != nil {
		quien := strings.TrimSpace(*req.MaintainerID)
		if quien != "" && !s.repo.IsMember(orgID, quien) {
			return nil, ErrNotAColleague
		}
		fields["maintainer_id"] = quien
	}
	// Por nombre, para quien no tiene la lista de gente delante. Vacío sigue
	// significando «déjalo sin dueño», igual que por id.
	if req.Maintainer != nil {
		nombre := strings.TrimSpace(*req.Maintainer)
		if nombre == "" {
			fields["maintainer_id"] = ""
		} else {
			quienes := s.repo.MembersMatching(orgID, nombre)
			if len(quienes) != 1 {
				return nil, &ErrNoSuchColleague{
					Buscado:  nombre,
					Opciones: aQuienesSePuedeNombrar(quienes, s.repo.OrgMemberNames(orgID)),
				}
			}
			fields["maintainer_id"] = quienes[0].ID
		}
	}
	if req.PinnedLine != nil {
		fields["pinned_line"] = strings.TrimSpace(*req.PinnedLine)
	}
	if req.Reviewed != nil {
		if *req.Reviewed {
			ahora := time.Now()
			fields["reviewed_at"] = ahora
			// Quién lo confirmó, y no quién lo pidió: la firma es la mitad del
			// dato. «Revisado» sin nombre no se le puede preguntar a nadie.
			fields["reviewed_by"] = userID
			// Y firmar contesta la petición que hubiera: dejarla a la vista
			// después diría que falta algo que ya se hizo (#92).
			fields["review_requested_at"] = nil
			fields["review_requested_by"] = ""
			fields["review_request_note"] = ""
			// Y deja atrás los cambios pedidos: firmar dice que ya está bien.
			clearChangesRequested(fields)
		} else {
			fields["reviewed_at"] = nil
			fields["reviewed_by"] = ""
		}
	}
	d, err := s.repo.Patch(orgID, kind, ownerID, fields)
	if err != nil {
		return nil, err
	}
	s.stampAuthor(d)
	return d, nil
}

// RequestReview deja pedida la revisión de un documento y avisa a quien puede
// hacerla (#92).
//
// Pedir no es firmar. Lo puede hacer cualquiera con permiso de escribir en el
// doc —un agente incluido—, porque no afirma nada sobre el contenido: sólo dice
// «esto cambió, que alguien lo lea». La firma sigue siendo de una persona en su
// sesión.
//
// Pedirla otra vez sobre una pendiente la renueva —fecha, quién y nota— en vez
// de apilar peticiones: lo que importa es que hay algo que mirar, no cuántas
// veces se dijo.
func (s *DocService) RequestReview(
	orgID string, kind domain.DocOwnerKind, ownerID, userID, via string, req domain.ReviewRequest,
) (*domain.Doc, error) {
	fields := map[string]any{
		"review_requested_at": time.Now(),
		"review_requested_by": userID,
		"review_request_note": strings.TrimSpace(req.Note),
	}
	// Volver a pedir revisión es decir «ya lo corregí, míralo otra vez»: los
	// cambios pedidos quedan contestados (command-and-control-616).
	clearChangesRequested(fields)
	d, err := s.repo.Patch(orgID, kind, ownerID, fields)
	if err != nil {
		return nil, err
	}
	s.stampAuthor(d)
	if s.inbox != nil {
		admins, _ := s.repo.SuperadminIDs()
		nombre := s.repo.OwnerName(kind, ownerID)
		for _, uid := range reviewRecipients(d.MaintainerID, userID, admins) {
			s.inbox.Notify(domain.Aviso{
				UserID: uid,
				OrgID:  orgID,
				Kind:   "doc:review",
				// Sólo la clave: la frase la escribe la campana en el idioma de
				// quien la lee (ver TestNadieEscribeLaFraseQueOtroVaALeer).
				TitleKey:  "notify.doc.review",
				TitleArgs: map[string]string{"doc": nombre},
				Body:      strings.TrimSpace(req.Note),
				Link:      "/tasks?doc=" + string(kind) + ":" + ownerID,
				Via:       via,
				Group:     domain.DocGroup(string(kind), ownerID),
			})
		}
	}
	return d, nil
}

// reviewRecipients: el responsable del doc y quienes pueden firmar, sin repetir
// y sin quien la pidió.
//
// El responsable porque es quien sabe si el contenido sigue siendo verdad; los
// superadmins porque hoy son los únicos que pueden firmar, y avisar sólo al
// responsable sería pedirle algo que quizá no puede cumplir. Quien la pide no:
// que te avise de lo que acabas de hacer es el fallo que ya se quitó del chat.
func reviewRecipients(maintainerID, requesterID string, superadmins []string) []string {
	var out []string
	seen := map[string]bool{requesterID: true, "": true}
	for _, id := range append([]string{maintainerID}, superadmins...) {
		if !seen[id] {
			seen[id] = true
			out = append(out, id)
		}
	}
	return out
}

func clearChangesRequested(fields map[string]any) {
	fields["changes_requested_at"] = nil
	fields["changes_requested_by"] = ""
	fields["changes_request_note"] = ""
}

// RequestChanges deja dicho que el documento no está bien todavía, con qué
// corregir, y avisa a quien pidió la revisión (command-and-control-616).
//
// Contesta la revisión pedida, como firmarla: dejarla a la vista diría que
// falta un veredicto que ya se dio. Quien la pidió es quien tiene que
// corregir, así que es a quien se avisa; si nadie la pidió, al responsable del
// doc. Nunca a quien pide los cambios.
//
// Quién puede pedirlos lo decide el handler (DocChangesRequester): aquí ya
// llega una persona.
func (s *DocService) RequestChanges(
	orgID string, kind domain.DocOwnerKind, ownerID, userID string, req domain.ChangesRequest,
) (*domain.Doc, error) {
	note := strings.TrimSpace(req.Note)
	if note == "" {
		return nil, ErrChangesNeedANote
	}
	before, err := s.repo.Find(kind, ownerID)
	if err != nil {
		return nil, err
	}
	d, err := s.repo.Patch(orgID, kind, ownerID, map[string]any{
		"changes_requested_at": time.Now(),
		"changes_requested_by": userID,
		"changes_request_note": note,
		"review_requested_at":  nil,
		"review_requested_by":  "",
		"review_request_note":  "",
	})
	if err != nil {
		return nil, err
	}
	s.stampAuthor(d)
	recipient := ""
	if before != nil {
		recipient = before.ReviewRequestedBy
		if recipient == "" {
			recipient = before.MaintainerID
		}
	}
	if s.inbox != nil && recipient != "" && recipient != userID {
		s.inbox.Notify(domain.Aviso{
			UserID:    recipient,
			OrgID:     orgID,
			Kind:      "doc:changes",
			TitleKey:  "notify.doc.changes",
			TitleArgs: map[string]string{"doc": s.repo.OwnerName(kind, ownerID)},
			Body:      note,
			Link:      "/tasks?doc=" + string(kind) + ":" + ownerID,
			Via:       domain.ViaApp,
			Group:     domain.DocGroup(string(kind), ownerID),
		})
	}
	return d, nil
}
