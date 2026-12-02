package autoschematic

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"testing"
	"time"

	pb "github.com/autoschematic-sh/autoschematic/autoschematic-sdk-go/generated/connectorpb"
	"google.golang.org/grpc"
	"google.golang.org/grpc/codes"
	"google.golang.org/grpc/credentials/insecure"
	"google.golang.org/grpc/status"
)

type testConnector struct{ BaseConnector }

func (testConnector) Filter(context.Context, string) (FilterResponse, error) {
	return FilterResource | FilterBundle, nil
}
func (testConnector) List(context.Context, string) ([]string, error) {
	return []string{"widgets/foo.ron"}, nil
}
func (testConnector) Get(_ context.Context, addr string) (GetResponse, error) {
	if addr == "error" {
		return GetResponse{}, errors.New("provider failed")
	}
	return GetResponse{Exists: true, ResourceDefinition: []byte("Widget()"), Outputs: map[string]string{"id": "123"}}, nil
}
func (testConnector) Plan(_ context.Context, _ string, current, desired []byte) ([]PlanResponseElement, error) {
	if current != nil || string(desired) != "Widget()" {
		return nil, errors.New("incorrect optional payload")
	}
	return []PlanResponseElement{{OpDefinition: "create", WritesOutputs: []string{"id"}, FriendlyMessage: "Create widget"}}, nil
}
func (testConnector) OpExec(context.Context, string, string) (OpExecResponse, error) {
	return OpExecResponse{Outputs: map[string]string{"id": "123"}, FriendlyMessage: "Created"}, nil
}

func TestLocalTransport(t *testing.T) {
	path, dial := testTransport(t)
	server, listener, err := CreateConnectorServer(testConnector{}, path)
	if err != nil {
		t.Fatal(err)
	}
	defer server.Stop()
	go server.Serve(listener)
	conn, err := grpc.NewClient("passthrough:///connector", grpc.WithContextDialer(dial), grpc.WithTransportCredentials(insecure.NewCredentials()))
	if err != nil {
		t.Fatal(err)
	}
	defer conn.Close()
	client := pb.NewConnectorClient(conn)
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	if _, err := client.Init(ctx, &pb.Empty{}); err != nil {
		t.Fatal(err)
	}
	version, err := client.Version(ctx, &pb.Empty{})
	if err != nil || version.GetVersion() != Version {
		t.Fatalf("version: %v %v", version, err)
	}
	filter, err := client.Filter(ctx, &pb.FilterRequest{})
	if err != nil || filter.GetBitmask() != 6 {
		t.Fatalf("filter: %v %v", filter, err)
	}
	list, err := client.List(ctx, &pb.ListRequest{})
	if err != nil || len(list.GetAddrs()) != 1 {
		t.Fatalf("list: %v %v", list, err)
	}
	got, err := client.Get(ctx, &pb.GetRequest{})
	if err != nil || !got.GetExists() || got.GetOutputs()["id"] != "123" || string(got.GetResourceDefinition()) != "Widget()" {
		t.Fatalf("get: %v %v", got, err)
	}
	_, err = client.Get(ctx, &pb.GetRequest{Addr: "error"})
	if status.Code(err) != codes.Internal {
		t.Fatalf("provider error: %v", err)
	}
	plan, err := client.Plan(ctx, &pb.PlanRequest{Desired: []byte("Widget()")})
	if err != nil || len(plan.GetOps()) != 1 || plan.Ops[0].GetWritesOutputs()[0] != "id" {
		t.Fatalf("plan: %v %v", plan, err)
	}
	op, err := client.OpExec(ctx, &pb.OpExecRequest{Op: "create"})
	if err != nil || op.GetOutputs()["id"] != "123" {
		t.Fatalf("exec: %v %v", op, err)
	}
	virt, err := client.AddrVirtToPhy(ctx, &pb.AddrVirtToPhyRequest{Addr: "widget"})
	if err != nil || virt.GetNull().GetPath() != "widget" {
		t.Fatalf("virt: %v %v", virt, err)
	}
	phy, err := client.AddrPhyToVirt(ctx, &pb.AddrPhyToVirtRequest{Addr: "widget"})
	if err != nil || !phy.GetHasVirt() || phy.GetVirtAddr() != "widget" {
		t.Fatalf("phy: %v %v", phy, err)
	}
	eq, err := client.Eq(ctx, &pb.EqRequest{A: []byte("same"), B: []byte("same")})
	if err != nil || !eq.GetEqual() {
		t.Fatalf("eq: %v %v", eq, err)
	}
	_, err = client.GetDocstring(ctx, &pb.GetDocRequest{})
	if status.Code(err) != codes.InvalidArgument {
		t.Fatalf("missing doc ident: %v", err)
	}
}

func TestSocketPathDoesNotOverwriteExistingFiles(t *testing.T) {
	path := filepath.Join(t.TempDir(), "important")
	if err := os.WriteFile(path, []byte("keep"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, _, err := CreateConnectorServer(testConnector{}, path); err == nil {
		t.Fatal("overwrote existing file")
	}
	body, err := os.ReadFile(path)
	if err != nil || string(body) != "keep" {
		t.Fatalf("original file: %q %v", body, err)
	}
}

func TestLaunchErrorsAreDumped(t *testing.T) {
	for _, panicFactory := range []bool{false, true} {
		path := filepath.Join(t.TempDir(), "error.txt")
		err := runConnector(func(string, string) (Connector, error) {
			if panicFactory {
				panic("factory failed")
			}
			return nil, errors.New("factory failed")
		}, []string{"test", "prefix", "unused.sock", path})
		if err == nil {
			t.Fatal("expected launch failure")
		}
		body, readErr := os.ReadFile(path)
		if readErr != nil || string(body) != err.Error() {
			t.Fatalf("error dump: %q %v", body, readErr)
		}
	}
}
