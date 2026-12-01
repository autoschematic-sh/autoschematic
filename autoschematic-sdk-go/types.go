package autoschematic

import (
	"bytes"
	"context"
)

type FilterResponse uint32

const (
	FilterNone     FilterResponse = 0
	FilterConfig   FilterResponse = 1
	FilterResource FilterResponse = 2
	FilterBundle   FilterResponse = 4
	FilterTask     FilterResponse = 8
	FilterMetric   FilterResponse = 16
)

type GetResponse struct {
	Exists             bool
	ResourceDefinition []byte
	VirtAddr           string
	Outputs            map[string]string
}

type PlanResponseElement struct {
	OpDefinition    string
	WritesOutputs   []string
	FriendlyMessage string
}

type OpExecResponse struct {
	Outputs         map[string]string
	FriendlyMessage string
}

type ReadOutput struct {
	Addr string
	Key  string
}

type VirtToPhyResponse interface {
	isVirtToPhyResponse()
}

type VirtToPhyNotPresent struct{}

func (VirtToPhyNotPresent) isVirtToPhyResponse() {}

type VirtToPhyDeferred struct {
	Reads []ReadOutput
}

func (VirtToPhyDeferred) isVirtToPhyResponse() {}

type VirtToPhyPresent struct {
	Path string
}

func (VirtToPhyPresent) isVirtToPhyResponse() {}

type VirtToPhyNull struct {
	Path string
}

func (VirtToPhyNull) isVirtToPhyResponse() {}

type Skeleton struct {
	Addr string
	Body []byte
}

type DocIdent interface {
	isDocIdent()
}

type StructIdent struct {
	Name string
}

func (StructIdent) isDocIdent() {}

type FieldIdent struct {
	Parent string
	Name   string
}

func (FieldIdent) isDocIdent() {}

type EnumVariantIdent struct {
	Parent string
	Name   string
}

func (EnumVariantIdent) isDocIdent() {}

type GetDocResponse struct {
	Type     string
	Markdown string
	Fields   []string
}

type DiagnosticPosition struct {
	Line uint32
	Col  uint32
}

type DiagnosticSpan struct {
	Start DiagnosticPosition
	End   DiagnosticPosition
}

type Diagnostic struct {
	Severity uint32
	Span     DiagnosticSpan
	Message  string
}

type TaskExecResponse struct {
	NextState       []byte
	ModifiedFiles   []string
	Outputs         map[string]string
	Secrets         map[string]string
	FriendlyMessage string
	DelayUntil      uint64
}

type UnbundleItem struct {
	Addr     string
	Contents []byte
}

type Connector interface {
	Init(ctx context.Context) error
	Filter(ctx context.Context, addr string) (FilterResponse, error)
	List(ctx context.Context, subpath string) ([]string, error)
	Subpaths(ctx context.Context) ([]string, error)
	Get(ctx context.Context, addr string) (GetResponse, error)
	Plan(ctx context.Context, addr string, current []byte, desired []byte) ([]PlanResponseElement, error)
	OpExec(ctx context.Context, addr string, op string) (OpExecResponse, error)
	AddrVirtToPhy(ctx context.Context, addr string) (VirtToPhyResponse, error)
	AddrPhyToVirt(ctx context.Context, addr string) (*string, error)
	GetSkeletons(ctx context.Context) ([]Skeleton, error)
	GetDocstring(ctx context.Context, addr string, ident DocIdent) (*GetDocResponse, error)
	Eq(ctx context.Context, addr string, a []byte, b []byte) (bool, error)
	Diag(ctx context.Context, addr string, a []byte) ([]Diagnostic, error)
	TaskExec(ctx context.Context, addr string, body []byte, arg []byte, state []byte) (TaskExecResponse, error)
	Unbundle(ctx context.Context, addr string, bundle []byte) ([]UnbundleItem, error)
}

// BaseConnector provides defaults for the optional parts of the connector API.
// Embed it in your connector and implement the required methods.
type BaseConnector struct{}

func (BaseConnector) Init(context.Context) error {
	return nil
}

func (BaseConnector) Subpaths(context.Context) ([]string, error) {
	return []string{"./"}, nil
}

func (BaseConnector) AddrVirtToPhy(_ context.Context, addr string) (VirtToPhyResponse, error) {
	return VirtToPhyNull{Path: addr}, nil
}

func (BaseConnector) AddrPhyToVirt(_ context.Context, addr string) (*string, error) {
	return &addr, nil
}

func (BaseConnector) GetSkeletons(context.Context) ([]Skeleton, error) {
	return nil, nil
}

func (BaseConnector) GetDocstring(context.Context, string, DocIdent) (*GetDocResponse, error) {
	return nil, nil
}

func (BaseConnector) Eq(_ context.Context, _ string, a []byte, b []byte) (bool, error) {
	return bytes.Equal(a, b), nil
}

func (BaseConnector) Diag(context.Context, string, []byte) ([]Diagnostic, error) {
	return nil, nil
}

func (BaseConnector) TaskExec(context.Context, string, []byte, []byte, []byte) (TaskExecResponse, error) {
	return TaskExecResponse{}, nil
}

func (BaseConnector) Unbundle(context.Context, string, []byte) ([]UnbundleItem, error) {
	return nil, nil
}
