package autoschematic

import (
	"context"
	"fmt"
	"net"
	"os"

	"github.com/autoschematic-sh/autoschematic/autoschematic-sdk-go/generated/connectorpb"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/status"
)

type connectorServer struct {
	connectorpb.UnimplementedConnectorServer
	impl Connector
}

func (s *connectorServer) Init(ctx context.Context, _ *connectorpb.Empty) (*connectorpb.Empty, error) {
	if err := s.impl.Init(ctx); err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.Empty{}, nil
}

func (s *connectorServer) Version(context.Context, *connectorpb.Empty) (*connectorpb.VersionResponse, error) {
	return &connectorpb.VersionResponse{Version: Version}, nil
}

func (s *connectorServer) Filter(ctx context.Context, req *connectorpb.FilterRequest) (*connectorpb.FilterResponse, error) {
	resp, err := s.impl.Filter(ctx, req.GetAddr())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.FilterResponse{Bitmask: uint32(resp)}, nil
}

func (s *connectorServer) List(ctx context.Context, req *connectorpb.ListRequest) (*connectorpb.ListResponse, error) {
	addrs, err := s.impl.List(ctx, req.GetSubpath())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.ListResponse{Addrs: addrs}, nil
}

func (s *connectorServer) Subpaths(ctx context.Context, _ *connectorpb.Empty) (*connectorpb.SubpathsResponse, error) {
	subpaths, err := s.impl.Subpaths(ctx)
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.SubpathsResponse{Subpaths: subpaths}, nil
}

func (s *connectorServer) Get(ctx context.Context, req *connectorpb.GetRequest) (*connectorpb.GetResponse, error) {
	resp, err := s.impl.Get(ctx, req.GetAddr())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	if !resp.Exists {
		return &connectorpb.GetResponse{Exists: false}, nil
	}

	return &connectorpb.GetResponse{
		Exists:             true,
		ResourceDefinition: resp.ResourceDefinition,
		VirtAddr:           resp.VirtAddr,
		Outputs:            resp.Outputs,
	}, nil
}

func (s *connectorServer) Plan(ctx context.Context, req *connectorpb.PlanRequest) (*connectorpb.PlanResponse, error) {
	ops, err := s.impl.Plan(
		ctx,
		req.GetAddr(),
		optionalBytes(req.GetCurrent()),
		optionalBytes(req.GetDesired()),
	)
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	protoOps := make([]*connectorpb.PlanResponseElement, 0, len(ops))
	for _, op := range ops {
		protoOps = append(protoOps, &connectorpb.PlanResponseElement{
			OpDefinition:    op.OpDefinition,
			WritesOutputs:   op.WritesOutputs,
			FriendlyMessage: op.FriendlyMessage,
		})
	}

	return &connectorpb.PlanResponse{Ops: protoOps}, nil
}

func (s *connectorServer) OpExec(ctx context.Context, req *connectorpb.OpExecRequest) (*connectorpb.OpExecResponse, error) {
	resp, err := s.impl.OpExec(ctx, req.GetAddr(), req.GetOp())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.OpExecResponse{
		Outputs:         resp.Outputs,
		FriendlyMessage: resp.FriendlyMessage,
	}, nil
}

func (s *connectorServer) AddrVirtToPhy(ctx context.Context, req *connectorpb.AddrVirtToPhyRequest) (*connectorpb.AddrVirtToPhyResponse, error) {
	resp, err := s.impl.AddrVirtToPhy(ctx, req.GetAddr())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	out := &connectorpb.AddrVirtToPhyResponse{}
	switch v := resp.(type) {
	case VirtToPhyNotPresent:
		out.Result = &connectorpb.AddrVirtToPhyResponse_NotPresent{NotPresent: &connectorpb.Empty{}}
	case VirtToPhyDeferred:
		reads := make([]*connectorpb.ReadOutput, 0, len(v.Reads))
		for _, read := range v.Reads {
			reads = append(reads, &connectorpb.ReadOutput{
				Addr: read.Addr,
				Key:  read.Key,
			})
		}
		out.Result = &connectorpb.AddrVirtToPhyResponse_Deferred{
			Deferred: &connectorpb.Deferred{Reads: reads},
		}
	case VirtToPhyPresent:
		out.Result = &connectorpb.AddrVirtToPhyResponse_Present{
			Present: &connectorpb.Path{Path: v.Path},
		}
	case VirtToPhyNull:
		out.Result = &connectorpb.AddrVirtToPhyResponse_Null{
			Null: &connectorpb.Path{Path: v.Path},
		}
	default:
		return nil, status.Errorf(codes.Internal, "unknown VirtToPhy response %T", resp)
	}

	return out, nil
}

func (s *connectorServer) AddrPhyToVirt(ctx context.Context, req *connectorpb.AddrPhyToVirtRequest) (*connectorpb.AddrPhyToVirtResponse, error) {
	virtAddr, err := s.impl.AddrPhyToVirt(ctx, req.GetAddr())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	if virtAddr == nil {
		return &connectorpb.AddrPhyToVirtResponse{HasVirt: false}, nil
	}

	return &connectorpb.AddrPhyToVirtResponse{
		HasVirt:  true,
		VirtAddr: *virtAddr,
	}, nil
}

func (s *connectorServer) GetSkeletons(ctx context.Context, _ *connectorpb.Empty) (*connectorpb.GetSkeletonsResponse, error) {
	skeletons, err := s.impl.GetSkeletons(ctx)
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	items := make([]*connectorpb.Skeleton, 0, len(skeletons))
	for _, skeleton := range skeletons {
		items = append(items, &connectorpb.Skeleton{
			Addr: skeleton.Addr,
			Body: skeleton.Body,
		})
	}

	return &connectorpb.GetSkeletonsResponse{Skeletons: items}, nil
}

func (s *connectorServer) GetDocstring(ctx context.Context, req *connectorpb.GetDocRequest) (*connectorpb.GetDocResponse, error) {
	ident, err := decodeDocIdent(req.GetIdent())
	if err != nil {
		return nil, err
	}

	resp, callErr := s.impl.GetDocstring(ctx, req.GetAddr(), ident)
	if callErr != nil {
		return nil, status.Error(codes.Internal, callErr.Error())
	}

	if resp == nil {
		return &connectorpb.GetDocResponse{HasDoc: false}, nil
	}

	return &connectorpb.GetDocResponse{
		HasDoc:   true,
		Type:     resp.Type,
		Markdown: resp.Markdown,
		Fields:   resp.Fields,
	}, nil
}

func (s *connectorServer) Eq(ctx context.Context, req *connectorpb.EqRequest) (*connectorpb.EqResponse, error) {
	equal, err := s.impl.Eq(ctx, req.GetAddr(), req.GetA(), req.GetB())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.EqResponse{Equal: equal}, nil
}

func (s *connectorServer) Diag(ctx context.Context, req *connectorpb.DiagRequest) (*connectorpb.DiagResponse, error) {
	diagnostics, err := s.impl.Diag(ctx, req.GetAddr(), req.GetA())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	items := make([]*connectorpb.Diagnostic, 0, len(diagnostics))
	for _, diagnostic := range diagnostics {
		items = append(items, &connectorpb.Diagnostic{
			Severity: diagnostic.Severity,
			Span: &connectorpb.DiagnosticSpan{
				Start: &connectorpb.DiagnosticPosition{
					Line: diagnostic.Span.Start.Line,
					Col:  diagnostic.Span.Start.Col,
				},
				End: &connectorpb.DiagnosticPosition{
					Line: diagnostic.Span.End.Line,
					Col:  diagnostic.Span.End.Col,
				},
			},
			Message: diagnostic.Message,
		})
	}

	return &connectorpb.DiagResponse{Diagnostics: items}, nil
}

func (s *connectorServer) TaskExec(ctx context.Context, req *connectorpb.TaskExecRequest) (*connectorpb.TaskExecResponse, error) {
	resp, err := s.impl.TaskExec(
		ctx,
		req.GetAddr(),
		req.GetBody(),
		optionalBytes(req.GetArg()),
		optionalBytes(req.GetState()),
	)
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	return &connectorpb.TaskExecResponse{
		NextState:       resp.NextState,
		ModifiedFiles:   resp.ModifiedFiles,
		Outputs:         resp.Outputs,
		Secrets:         resp.Secrets,
		FriendlyMessage: resp.FriendlyMessage,
		DelayUntil:      resp.DelayUntil,
	}, nil
}

func (s *connectorServer) Unbundle(ctx context.Context, req *connectorpb.UnbundleRequest) (*connectorpb.UnbundleResponse, error) {
	bundles, err := s.impl.Unbundle(ctx, req.GetAddr(), req.GetBundle())
	if err != nil {
		return nil, status.Error(codes.Internal, err.Error())
	}

	items := make([]*connectorpb.UnbundleResponseElement, 0, len(bundles))
	for _, bundle := range bundles {
		items = append(items, &connectorpb.UnbundleResponseElement{
			Addr:     bundle.Addr,
			Contents: bundle.Contents,
		})
	}

	return &connectorpb.UnbundleResponse{Bundles: items}, nil
}

func CreateConnectorServer(impl Connector, socketPath string) (*grpc.Server, net.Listener, error) {
	if err := os.Remove(socketPath); err != nil && !os.IsNotExist(err) {
		return nil, nil, fmt.Errorf("remove stale socket: %w", err)
	}

	listener, err := net.Listen("unix", socketPath)
	if err != nil {
		return nil, nil, fmt.Errorf("listen on %s: %w", socketPath, err)
	}

	server := grpc.NewServer()
	connectorpb.RegisterConnectorServer(server, &connectorServer{impl: impl})

	return server, listener, nil
}

func decodeDocIdent(protoIdent *connectorpb.DocIdent) (DocIdent, error) {
	if protoIdent == nil {
		return nil, status.Error(codes.InvalidArgument, "ident is required")
	}

	switch ident := protoIdent.Ident.(type) {
	case *connectorpb.DocIdent_Struct:
		return StructIdent{Name: ident.Struct.GetName()}, nil
	case *connectorpb.DocIdent_Field:
		return FieldIdent{
			Parent: ident.Field.GetParent(),
			Name:   ident.Field.GetName(),
		}, nil
	case *connectorpb.DocIdent_EnumVariant:
		return EnumVariantIdent{
			Parent: ident.EnumVariant.GetParent(),
			Name:   ident.EnumVariant.GetName(),
		}, nil
	default:
		return nil, status.Error(codes.InvalidArgument, "ident is required")
	}
}

func optionalBytes(in []byte) []byte {
	if len(in) == 0 {
		return nil
	}

	return in
}
