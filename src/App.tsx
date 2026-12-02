import { Button } from "@/components/ui/button";

export default function App() {
  return (
    <main className="flex min-h-screen flex-col items-center justify-center gap-4 bg-background p-6 text-foreground">
      <h1 className="text-2xl font-semibold">Puntual</h1>
      <p className="text-sm text-muted-foreground">Fichaje automático en tu horario teórico.</p>
      <div className="h-2 w-64 overflow-hidden rounded-full bg-muted">
        <div className="h-full w-2/3 bg-progress" />
      </div>
      <Button>Fichar ahora</Button>
    </main>
  );
}
