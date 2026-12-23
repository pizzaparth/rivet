import { Router } from "./index";

const Title = () => <h1>Rivet</h1>;

export function App() {
  const router = new Router();
  router.add("/home");
  return <Title />;
}
